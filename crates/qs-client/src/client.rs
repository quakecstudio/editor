// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_main.c, CL_ClearState, CL_AllocDlight, CL_DecayLights, CL_LerpPoint, CL_RelinkEntities, CL_ReadFromServer
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_parse.c, CL_EntityNum, CL_ParseStartSoundPacket, CL_ParseServerInfo, CL_ParseUpdate, CL_ParseBaseline, CL_ParseClientdata, CL_NewTranslation, CL_ParseStatic, CL_ParseStaticSound, CL_ParseServerMessage
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_tent.c, CL_InitTEnts, CL_ParseBeam, CL_ParseTEnt, CL_NewTempEntity, CL_UpdateTEnts
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/screen.c, SCR_UpdateScreen
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/view.c, V_UpdatePalette, V_CalcRefdef, V_RenderView, V_Init
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_DrawViewModel
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_screen.c, SCR_UpdateScreen
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_parse.c, CL_ParseUpdate, CL_ParseLocalSound, CL_ParseServerMessage
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/r_alias.c, R_SetupAliasFrame, R_SetupEntityTransform
// Ported from andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd: Quake/common.c, COM_AddGameDirectory
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_main.c, CL_ReadFromServer, CL_AllocDlight, CL_RelinkEntities
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_refrag.c, R_AddEfrags

//! The client's state and frame (`docs/spec/engine/client.md`, CLIENT-1 to CLIENT-7): the
//! server's messages read into the entity slots, the client data and the sounds; the
//! entities relinked and interpolated each frame; the dynamic lights, temporary entities
//! and beams; and the scene handed to the renderer.
//!
//! Implements CLIENT-1 to CLIENT-7, with PART and VIEW through their modules.

use qc_builtins::math::{anglemod, makevectors, vector_normalize};
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};

use qc_edict::SoundEntity;
use qs_sound::{Listener, Volumes};

mod demo;
mod game_state;
mod hexen2;
mod quakeworld;

pub use self::game_state::{GameState, GameStateError, GameStateMut};
pub use self::quakeworld::{
    PlayerNum, QW_MAX_EDICTS, QuakeWorld, QuakeWorldDemo, QuakeWorldSettings, Role, SKIN_HEIGHT,
    SKIN_WIDTH, SkinFault, SkinPic, Stage,
};

pub use self::hexen2::{
    BE_ON, BarSettings, BarTexts, Chunks, ClientEffect, DynamicLightSettings, EffectEntity,
    EffectEntityId, EffectRun, ExtraLights, FlashWay, H2_MAX_MODELS, H2_MAX_SOUNDS,
    H2_MAX_STATIC_ENTITIES, Hexen2, Hexen2Entity, IntermissionScreen, Intro, LightColors, Looks,
    Stream, StreamKind, StreamOwner, StringLine,
};
use self::hexen2::{BarFrame, H2_EF_NODRAW, H2_ROTATE_PHASE, H2_ROTATE_SPEED};
use crate::hud::Hexen2Screen;

pub use demo::{
    DEMO_MAX_MESSAGE, DEMO_NO_ANGLES, DEMO_NO_TRACK, Demo, DemoError, DemoFrame, DemoFrameError,
    DemoMessage, DemoPace, DemoRecorder, DemoState, DemoTrack,
};

use self::quakeworld::SimulatedView;
use crate::console::KeyDest;
use crate::devstats::{DevStat, DevStats, PrecacheWarning};
use crate::entity::{Baseline, Entity};
use crate::hud::{
    CenterMode, CenterPrint, CenterWrap, HUD_GAME_DEATHMATCH, HudInput, HudItem, Layout, Placed,
    PlayerReading, Sbar,
};
use crate::message::Reader;
use crate::models::{FrameInfo, ModelInfo, ModelKind, Models, Random, flags};
use crate::particles::hexen2::Hexen2ParticleError;
use crate::particles::{EXPLOSION_PARTICLES, PART_GRAVITY, Particles, Trail, TrailSpacing};
use crate::scene::{
    DrawLooks, DynamicLight, EntitySlot, LightKind, ParticleTexture, PoseBlend, Scene, SceneEntity,
    SceneParticle, StyleRates, WHITE_LIGHT, Wearing,
};
use crate::screen::{
    Link, Pause, Plaque, ScreenFrame, ScreenPic, ScreenSettings, ScreenState, Source,
};
use crate::view::{
    AXES, Contents, CrosshairSettings, Dialect, Drift, DriftRules, FULL_TURN, Footing, HALF_TURN,
    Hit, Refdef, ViewInput, ViewSettings, ViewSize, ViewState,
};
use crate::view::{Body, Camera, Hexen2View, Motion, RefdefBounds, ViewGame};
use qs_bsp::BSP_CONTENTS_SOLID;
use qs_sim::collision::Collision;
use qs_sim::keys::K_ESCAPE;
use qs_sim::protocol::{
    B_ALPHA, B_LARGEFRAME, B_LARGEMODEL, B_SCALE, EntAlpha, EntScale, FOURTH_SHIFT, HIGH_SHIFT,
    Protocol, ProtocolFlags, ProtocolVersion, QUAKESPASM_MAX_EDICTS, QUAKESPASM_MAX_MODELS,
    QUAKESPASM_MAX_SOUNDS, SND_LARGEENTITY, SU_AMMO2, SU_ARMOR2, SU_CELLS2, SU_EXTEND1, SU_EXTEND2,
    SU_NAILS2, SU_ROCKETS2, SU_SHELLS2, SU_WEAPON2, SU_WEAPONALPHA, SU_WEAPONFRAME2,
    SVC_SPAWNBASELINE2, SVC_SPAWNSTATIC2, SVC_SPAWNSTATICSOUND2, THIRD_SHIFT, U_ALPHA, U_EXTEND1,
    U_EXTEND2, U_FRAME2, U_LERPFINISH, U_MODEL2, U_SCALE, U_TRANS,
};
use qs_sim::{GameKind, ParseRules, ServerCounts, Words, next_line, tokenize};

/// `R_CheckEfrags`: "`if (cls.signon < 2) return; //don't spam when still parsing signon
/// packet full of static ents`" (VIEW-7.12).
const EFRAG_SIGNON: i32 = 2;

/// A count as C's `int` holds it, the largest for one past it (VIEW-7.10).
fn count_of(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// `IT_INVISIBILITY`, which hides the view model (REND-4.11).
const IT_INVISIBILITY: i32 = 524_288;

/// `MAX_SCOREBOARD` (CLIENT-1.1).
pub const CLIENT_MAX_SCOREBOARD: usize = 16;
/// `MAX_MODELS` (CLIENT-1.1).
pub const CLIENT_MAX_MODELS: usize = 256;
/// `MAX_SOUNDS` (CLIENT-1.1).
pub const CLIENT_MAX_SOUNDS: usize = 256;
/// `MAX_STATIC_ENTITIES` (CLIENT-1.3).
pub const CLIENT_MAX_STATIC_ENTITIES: usize = 128;
/// `MAX_VISEDICTS` (CLIENT-5.6).
pub const CLIENT_MAX_VISEDICTS: usize = 256;
/// `SIGNONS` (CLIENT-1.5).
pub const CLIENT_SIGNONS: i32 = 4;
/// `MAX_LIGHTSTYLES` (CLIENT-1.4).
pub const CLIENT_MAX_LIGHTSTYLES: usize = 64;
/// `MAX_EDICTS` (CLIENT-1.2).
pub const CLIENT_MAX_EDICTS: usize = 600;
/// `MAX_DLIGHTS` (CLIENT-5.7).
pub const CLIENT_MAX_DLIGHTS: usize = 32;
/// `CL_LerpPoint`'s dropped-packet gap (CLIENT-5.2).
pub const CLIENT_LERP_MAX_GAP: f32 = 0.1;
/// A move larger than this is a teleport (CLIENT-5.4).
pub const CLIENT_TELEPORT_DISTANCE: f32 = 100.0;
/// `bobjrotate`'s degrees per second (CLIENT-5.3).
pub const CLIENT_ROTATE_SPEED: f32 = 100.0;
/// `MAX_BEAMS` (CLIENT-6.2).
pub const CLIENT_MAX_BEAMS: usize = 24;
/// `MAX_TEMP_ENTITIES` (CLIENT-6.4).
pub const CLIENT_MAX_TEMP_ENTITIES: usize = 64;
/// How long a beam lives (CLIENT-6.2).
pub const CLIENT_BEAM_TIME: f32 = 0.2;
/// The units between a beam's segments (CLIENT-6.4).
pub const CLIENT_BEAM_STEP: f32 = 30.0;
/// `DEFAULT_VIEWHEIGHT` (CLIENT-3.1).
pub const CLIENT_DEFAULT_VIEWHEIGHT: f32 = 22.0;
/// How many entities, models, sounds, static entities, visible entities, dynamic lights, beams
/// and temporary entities a client keeps (CLIENT-8): QuakeSpasm's by default, id's in the
/// WinQuake mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientLimits {
    /// Entities a message names (CLIENT-1.2).
    pub edicts: usize,
    /// The model list's entries, entry 0 among them (CLIENT-1.1).
    pub models: usize,
    /// The sound list's entries, entry 0 among them (CLIENT-1.1).
    pub sounds: usize,
    /// Static entities (CLIENT-1.3).
    pub statics: usize,
    /// Entities drawn in a frame (CLIENT-5.6).
    pub visedicts: usize,
    /// Dynamic lights (CLIENT-5.7).
    pub dlights: usize,
    /// Beams (CLIENT-6.2).
    pub beams: usize,
    /// Temporary entities (CLIENT-6.4).
    pub temp_entities: usize,
}

impl ClientLimits {
    /// id's, `WinQuake/client.h` (CLIENT-8.2).
    pub const WINQUAKE: Self = Self {
        edicts: CLIENT_MAX_EDICTS,
        models: CLIENT_MAX_MODELS,
        sounds: CLIENT_MAX_SOUNDS,
        statics: CLIENT_MAX_STATIC_ENTITIES,
        visedicts: CLIENT_MAX_VISEDICTS,
        dlights: CLIENT_MAX_DLIGHTS,
        beams: CLIENT_MAX_BEAMS,
        temp_entities: CLIENT_MAX_TEMP_ENTITIES,
    };
    /// QuakeSpasm's, `Quake/client.h` at sezero/quakespasm@c9c8ee98 (CLIENT-8.1):
    /// `MAX_STATIC_ENTITIES 4096`, `MAX_VISEDICTS 4096`, `MAX_DLIGHTS 64`, `MAX_BEAMS 32`,
    /// `MAX_TEMP_ENTITIES 256`; and `Quake/quakedef.h`'s `MAX_EDICTS 32000`, `MAX_MODELS 4096`
    /// and `MAX_SOUNDS 2048`.
    pub const QUAKESPASM: Self = Self {
        edicts: QUAKESPASM_MAX_EDICTS,
        models: QUAKESPASM_MAX_MODELS,
        sounds: QUAKESPASM_MAX_SOUNDS,
        statics: 4096,
        visedicts: 4096,
        dlights: 64,
        beams: 32,
        temp_entities: 256,
    };
}

impl Default for ClientLimits {
    /// QuakeSpasm's (CLIENT-8.1).
    fn default() -> Self {
        Self::QUAKESPASM
    }
}

/// `MAX_CL_STATS` (CLIENT-1.4).
pub const CLIENT_MAX_STATS: usize = 32;
/// The gap after which an update restarts the animation lerp (CLIENT-7.1).
pub const CLIENT_LERP_RESET_GAP: f32 = 0.2;
/// A single pose's lerp time (CLIENT-7.3).
pub const CLIENT_LERP_SINGLE_POSE: f32 = 0.1;
/// A step's move lerp time (CLIENT-7.4).
pub const CLIENT_LERP_MOVE_TIME: f32 = 0.1;
/// The items whose pickup time is kept, `client.h`'s "`float item_gettime[32];`".
const ITEM_TIMES: usize = 32;
/// The bits of a palette index.
const PALETTE_MASK: i32 = 255;
/// `protocol.h`'s "`#define U_SIGNAL (1<<7)`": a message byte with it set is an entity update,
/// its other bits the update's first bits (`CL_ParseUpdate (cmd&127)`, `cl_parse.c`).
const U_SIGNAL: i32 = 1 << 7;
/// The bits of an update's first byte below [`U_SIGNAL`].
const U_SIGNAL_BITS: i32 = U_SIGNAL - 1;
/// How far a sound's entity is shifted above its channel, `S_StopSound(i>>3, i&7)`.
const SOUND_CHANNEL_SHIFT: i32 = 3;
/// A sound's channel bits, below its entity.
const SOUND_CHANNEL_MASK: i32 = (1 << SOUND_CHANNEL_SHIFT) - 1;
/// A particle effect's direction step, `MSG_ReadChar ()*(1.0/16)` (`R_ParseParticleEffect`).
const PARTICLE_DIRECTION_STEP: f64 = 1.0 / 16.0;
/// The count byte that means an explosion, `if (msgcount == 255) count = 1024;`.
const PARTICLE_EXPLOSION_MARKER: i32 = 255;
/// An entity a message sent the client (AGPLAY-2.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SentEntity {
    /// Its number, the edict's on the server.
    pub number: usize,
    /// Where the message put it.
    pub origin: [f32; 3],
    /// Its model ([`Client::model_name`]).
    pub model: ModelIndex,
    /// The frame it is drawn with: a brush model's 1 is its alternate textures, as a pressed
    /// button's (AGPLAY-2.13).
    pub frame: i32,
}

/// Which intermission `cl.intermission` shows (AGPLAY-2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntermissionKind {
    /// A level's end: Quake's `svc_intermission`, and Hexen II's screens but its finales.
    LevelEnd,
    /// The game's end: Quake's `svc_finale` and `svc_cutscene`, and Hexen II's intermissions
    /// 6 to 10, its end screens, the bundle's finale and the mission pack's end.
    Finale,
}

/// `cl.intermission` for `svc_intermission`, the level's end.
const INTERMISSION_LEVEL_END: i32 = 1;
/// `cl.intermission` for `svc_finale` (CLIENT-1.4).
const INTERMISSION_FINALE: i32 = 2;
/// `cl.intermission` for `svc_cutscene`.
const INTERMISSION_CUTSCENE: i32 = 3;
/// The divider's middle character, `\36` in `CL_ParseServerInfo`'s `Con_Printf`.
const DIVIDER_MIDDLE: u8 = 0x1e;
/// How many middle characters the divider has.
const DIVIDER_LENGTH: usize = 35;
/// The byte before the level's name, `Con_Printf ("%c%s\n", 2, str);` in
/// `CL_ParseServerInfo` and QuakeWorld's `CL_ParseServerData`.
const CONSOLE_MARK: u8 = 2;
/// The bits of a byte, by which an update's second bits byte is shifted (`i<<8`).
const BYTE_BITS: i32 = 8;
/// A short read as unsigned, `(unsigned short) MSG_ReadShort ()` (CLIENT-9.6, CLIENT-9.7).
const SHORT_BITS: i32 = 0xffff;
/// The low byte a FitzQuake high byte joins (CLIENT-9.3).
const LOW_BYTE: i32 = 0xff;
/// Nehahra's first float, 2 when a third, the fullbright value, follows (CLIENT-9.3).
const NEHAHRA_FULLBRIGHT: f32 = 2.0;
/// `rand()&0x7fff`, divided by the same for a random sync base (`CL_ParseUpdate`).
const SYNC_RANGE: i32 = 0x7fff;
/// The ammo stats after `STAT_SHELLS`, read in order (`for (i=0 ; i<4 ; i++)`).
const AMMO_STATS: usize = 4;
/// `MSG_ReadChar ()*16`: a velocity byte's step.
const VELOCITY_STEP: i32 = 16;
/// `MSG_ReadByte () / 64.0`: a sound's attenuation step.
const SOUND_ATTENUATION_STEP: f64 = 64.0;
/// `volume/255.0`: a sound's volume byte at full.
const SOUND_VOLUME_FULL: f64 = 255.0;
/// `R_RunParticleEffect (pos, vec3_origin, 20, 30)` for `TE_WIZSPIKE`.
const WIZSPIKE_EFFECT: (i32, i32) = (20, 30);
/// `R_RunParticleEffect (pos, vec3_origin, 226, 20)` for `TE_KNIGHTSPIKE`.
const KNIGHTSPIKE_EFFECT: (i32, i32) = (226, 20);
/// `R_RunParticleEffect (pos, vec3_origin, 0, 10)` for `TE_SPIKE`.
const SPIKE_EFFECT: (i32, i32) = (0, 10);
/// `R_RunParticleEffect (pos, vec3_origin, 0, 20)` for `TE_SUPERSPIKE` and `TE_GUNSHOT`.
const GUNSHOT_EFFECT: (i32, i32) = (0, 20);
/// `if ( rand() % 5 )`: one spike in five ricochets, the rest tink.
const RICOCHET_ODDS: i32 = 5;
/// `rnd = rand() & 3`: which ricochet sound.
const RICOCHET_MASK: i32 = 3;
/// An explosion's light: `dl->radius = 350; dl->die = cl.time + 0.5; dl->decay = 300;`.
const EXPLOSION_LIGHT_RADIUS: f32 = 350.0;
/// How long an explosion's light lasts.
const EXPLOSION_LIGHT_TIME: f32 = 0.5;
/// How fast an explosion's light fades.
const EXPLOSION_LIGHT_DECAY: f32 = 300.0;
/// An explosion's sound.
const EXPLOSION_SOUND: &str = "weapons/r_exp3.wav";
/// The beam models `CL_ParseBeam` is given for `TE_LIGHTNING1` to `TE_LIGHTNING3` and
/// `TE_BEAM`: [`CLIENT_BEAM_MODELS`] indices plus 1.
const LIGHTNING1_MODEL: usize = 1;
/// See [`LIGHTNING1_MODEL`].
const LIGHTNING2_MODEL: usize = 2;
/// See [`LIGHTNING1_MODEL`].
const LIGHTNING3_MODEL: usize = 3;
/// See [`LIGHTNING1_MODEL`].
const BEAM_MODEL: usize = 4;
/// `if (frac < -0.01)`: how far before the last message the time may fall before it is moved.
const LERP_BEHIND: f32 = -0.01;
/// `if (frac > 1.01)`: how far past the latest message the time may run.
const LERP_AHEAD: f32 = 1.01;
/// `dl->radius = 200 + (rand()&31)`: a muzzle flash's base radius.
const FLASH_RADIUS: f32 = 200.0;
/// `dl->radius = 200 + (rand()&31)`: a dim light's base radius.
const DIM_RADIUS: f32 = 200.0;
/// `dl->origin[2] += 16`: how far up a bright light is.
const BRIGHT_UP: f32 = 16.0;
/// `rand()&31`: what a light's radius may add.
const LIGHT_JITTER: i32 = 31;
/// `VectorMA (dl->origin, 18, fv, dl->origin)`: how far ahead a muzzle flash is.
const FLASH_AHEAD: f32 = 18.0;
/// `dl->origin[2] += 16`: how far up a muzzle flash is.
const FLASH_UP: f32 = 16.0;
/// `dl->minlight = 32`.
const FLASH_MINLIGHT: f32 = 32.0;
/// `dl->die = cl.time + 0.1`: how long a muzzle flash lasts.
const FLASH_TIME: f32 = 0.1;
/// `dl->radius = 400 + (rand()&31)`: a bright light's base radius.
const BRIGHT_RADIUS: f32 = 400.0;
/// `dl->die = cl.time + 0.001`: a light that lasts one frame.
const ONE_FRAME: f32 = 0.001;
/// `dl->radius = 200; dl->die = cl.time + 0.01;`: a rocket's light.
const ROCKET_LIGHT_RADIUS: f32 = 200.0;
/// See [`ROCKET_LIGHT_RADIUS`].
const ROCKET_LIGHT_TIME: f32 = 0.01;
/// A beam's segment pitch straight up and straight down (`CL_UpdateTEnts`).
const PITCH_UP: f32 = 90.0;
/// See [`PITCH_UP`].
const PITCH_DOWN: f32 = 270.0;
/// `rand()%360`: a beam segment's roll, in whole degrees.
const BEAM_ROLLS: i32 = 360;

/// `STAT_HEALTH` to `STAT_MONSTERS`: the indices into the stats (CLIENT-3).
pub mod stat {
    /// `STAT_HEALTH`.
    pub const HEALTH: usize = 0;
    /// `STAT_FRAGS`.
    pub const FRAGS: usize = 1;
    /// `STAT_WEAPON`.
    pub const WEAPON: usize = 2;
    /// `STAT_AMMO`.
    pub const AMMO: usize = 3;
    /// `STAT_ARMOR`.
    pub const ARMOR: usize = 4;
    /// `STAT_WEAPONFRAME`.
    pub const WEAPONFRAME: usize = 5;
    /// `STAT_SHELLS`.
    pub const SHELLS: usize = 6;
    /// `STAT_NAILS`.
    pub const NAILS: usize = 7;
    /// `STAT_ROCKETS`.
    pub const ROCKETS: usize = 8;
    /// `STAT_CELLS`.
    pub const CELLS: usize = 9;
    /// `STAT_ACTIVEWEAPON`.
    pub const ACTIVEWEAPON: usize = 10;
    /// `STAT_TOTALSECRETS`.
    pub const TOTALSECRETS: usize = 11;
    /// `STAT_TOTALMONSTERS`.
    pub const TOTALMONSTERS: usize = 12;
    /// `STAT_SECRETS`.
    pub const SECRETS: usize = 13;
    /// `STAT_MONSTERS`.
    pub const MONSTERS: usize = 14;
}

const SVC_NOP: i32 = 1;
const SVC_DISCONNECT: i32 = 2;
const SVC_UPDATESTAT: i32 = 3;
const SVC_VERSION: i32 = 4;
const SVC_SETVIEW: i32 = 5;
const SVC_SOUND: i32 = 6;
const SVC_TIME: i32 = 7;
const SVC_PRINT: i32 = 8;
const SVC_STUFFTEXT: i32 = 9;
const SVC_SETANGLE: i32 = 10;
const SVC_SERVERINFO: i32 = 11;
const SVC_LIGHTSTYLE: i32 = 12;
const SVC_UPDATENAME: i32 = 13;
const SVC_UPDATEFRAGS: i32 = 14;
const SVC_CLIENTDATA: i32 = 15;
const SVC_STOPSOUND: i32 = 16;
const SVC_UPDATECOLORS: i32 = 17;
const SVC_PARTICLE: i32 = 18;
const SVC_DAMAGE: i32 = 19;
const SVC_SPAWNSTATIC: i32 = 20;
const SVC_SPAWNBASELINE: i32 = 22;
const SVC_TEMP_ENTITY: i32 = 23;
const SVC_SETPAUSE: i32 = 24;
const SVC_SIGNONNUM: i32 = 25;
const SVC_CENTERPRINT: i32 = 26;
const SVC_KILLEDMONSTER: i32 = 27;
const SVC_FOUNDSECRET: i32 = 28;
const SVC_SPAWNSTATICSOUND: i32 = 29;
const SVC_INTERMISSION: i32 = 30;
const SVC_FINALE: i32 = 31;
const SVC_CDTRACK: i32 = 32;
const SVC_SELLSCREEN: i32 = 33;
const SVC_CUTSCENE: i32 = 34;
/// `svc_achievement`, the rerelease's (RRE-2.3).
const SVC_ACHIEVEMENT: i32 = 52;
/// `svc_localsound`, the rerelease's (RRE-2.2).
const SVC_LOCALSOUND: i32 = 56;
/// `SND_LARGESOUND`: the sound index is a short (RRE-2.1).
const SND_LARGESOUND: i32 = 1 << 4;

const U_MOREBITS: i32 = 1 << 0;
const U_ORIGIN1: i32 = 1 << 1;
const U_ORIGIN2: i32 = 1 << 2;
const U_ORIGIN3: i32 = 1 << 3;
const U_ANGLE2: i32 = 1 << 4;
const U_STEP: i32 = 1 << 5;
const U_FRAME: i32 = 1 << 6;
const U_ANGLE1: i32 = 1 << 8;
const U_ANGLE3: i32 = 1 << 9;
const U_MODEL: i32 = 1 << 10;
const U_COLORMAP: i32 = 1 << 11;
const U_SKIN: i32 = 1 << 12;
const U_EFFECTS: i32 = 1 << 13;
const U_LONGENTITY: i32 = 1 << 14;

const SU_VIEWHEIGHT: i32 = 1 << 0;
const SU_IDEALPITCH: i32 = 1 << 1;
const SU_PUNCH1: i32 = 1 << 2;
const SU_VELOCITY1: i32 = 1 << 5;
const SU_ONGROUND: i32 = 1 << 10;
const SU_INWATER: i32 = 1 << 11;
const SU_WEAPONFRAME: i32 = 1 << 12;
const SU_ARMOR: i32 = 1 << 13;
const SU_WEAPON: i32 = 1 << 14;

const SND_VOLUME: i32 = 1;
const SND_ATTENUATION: i32 = 2;
const SND_PACKET_VOLUME: i32 = 255;
const SND_PACKET_ATTENUATION: f32 = 1.0;

const EF_BRIGHTFIELD: i32 = 1;
const EF_MUZZLEFLASH: i32 = 2;
const EF_BRIGHTLIGHT: i32 = 4;
const EF_DIMLIGHT: i32 = 8;
/// The 2021 rerelease's quad damage and pentagram lights, QuakeSpasm's `EF_QEX_QUADLIGHT` and
/// `EF_QEX_PENTALIGHT` (`Quake/gl_model.h`), and their colours (CLIENT-5.8).
const EF_QEX_QUADLIGHT: i32 = 16;
const EF_QEX_PENTALIGHT: i32 = 32;
const QUAD_COLOR: [f32; 3] = [0.25, 0.25, 1.0];
const PENTA_COLOR: [f32; 3] = [1.0, 0.25, 0.25];

const TE_SPIKE: i32 = 0;
const TE_SUPERSPIKE: i32 = 1;
const TE_GUNSHOT: i32 = 2;
const TE_EXPLOSION: i32 = 3;
const TE_TAREXPLOSION: i32 = 4;
const TE_LIGHTNING1: i32 = 5;
const TE_LIGHTNING2: i32 = 6;
const TE_WIZSPIKE: i32 = 7;
const TE_KNIGHTSPIKE: i32 = 8;
const TE_LIGHTNING3: i32 = 9;
const TE_LAVASPLASH: i32 = 10;
const TE_TELEPORT: i32 = 11;
const TE_EXPLOSION2: i32 = 12;
const TE_BEAM: i32 = 13;

/// The sounds the temporary entities play, precached by the client (CLIENT-6.1).
pub const CLIENT_TENT_SOUNDS: [&str; 7] = [
    "wizard/hit.wav",
    "hknight/hit.wav",
    "weapons/tink1.wav",
    "weapons/ric1.wav",
    "weapons/ric2.wav",
    "weapons/ric3.wav",
    "weapons/r_exp3.wav",
];

/// The beam models (CLIENT-6.2).
pub const CLIENT_BEAM_MODELS: [&str; 4] = [
    "progs/bolt.mdl",
    "progs/bolt2.mdl",
    "progs/bolt3.mdl",
    "progs/beam.mdl",
];

/// Hexen II's screen past the view for a frame (H2-23, H2-24).
#[derive(Clone, Debug, Default)]
struct Hexen2Hud {
    /// `Sbar_Draw`, then the plaque and the objectives.
    bar: Vec<Placed>,
    /// `SB_IntermissionOverlay`.
    overlay: Vec<Placed>,
    /// The centre print.
    center: Vec<Placed>,
}

/// The branch of `SCR_UpdateScreen` a frame takes, for the crosshair and the screen's
/// pictures, which only the ordinary one draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Branch {
    /// The intermission's, or a finale's.
    Intermission,
    /// The rest.
    Ordinary,
}

/// Why a message could not be read: id's `Host_Error` and `Sys_Error` texts (CLIENT-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// `CL_ParseServerMessage: Bad server message`: a read ran past the end.
    BadMessage,
    /// QuakeWorld's `Demo message > MAX_MSGLEN` (QW-26.5).
    DemoTooLong,
    /// `CL_ParseServerMessage: Illegible server message`: an unknown command.
    Illegible(i32),
    /// `CL_ParseLocalSound: <n> > MAX_SOUNDS` (RRE-2.2).
    LocalSound(i32),
    /// `Server returned version <n>, not 15 or 666 or 999` (CLIENT-9.2).
    Version(i32),
    /// `CL_ParseStartSoundPacket: <n> > MAX_SOUNDS` (CLIENT-9.7).
    SoundNumber(i32),
    /// `Bad maxclients (<n>) from server`.
    MaxClients(i32),
    /// `Server sent too many model precaches` or sound precaches.
    TooManyPrecaches,
    /// `Model <name> not found`.
    ModelNotFound(String),
    /// `CL_EntityNum: <n> is an invalid number`.
    EntityNumber(i32),
    /// `CL_ParseModel: bad modnum`.
    BadModel(i32),
    /// `i >= cl.maxclients`: a colormap past the client slots.
    BadColormap(i32),
    /// `Too many static entities`.
    TooManyStatics,
    /// `CL_ParseStartSoundPacket: ent = <n>`.
    SoundEntity(i32),
    /// `svc_lightstyle > MAX_LIGHTSTYLES`.
    LightStyle(i32),
    /// `svc_updatename > MAX_SCOREBOARD` and its siblings.
    Scoreboard(i32),
    /// `Received signon <n> when at <m>`.
    Signon(i32, i32),
    /// `svc_updatestat: <n> is invalid`.
    Stat(i32),
    /// `CL_ParseTEnt: bad type`.
    TempEntity(i32),
    /// `CL_ParsePacketEntities: newindex == MAX_PACKET_ENTITIES` (QW-14.12).
    PacketEntities,
    /// A QuakeWorld message read by a client of another game, which has no QuakeWorld state.
    NotQuakeWorld,
    /// The prediction's player move reached a clipnode outside its hull, `Sys_Error`
    /// (QW-14.14).
    Predict(String),
    /// Hexen II's `CL_ParseServerMessage: Server is protocol <n> instead of 19 or 20`
    /// (H2-18.1).
    ServerProtocol(i32),
    /// A Hexen II effect that stops uHexen2 (H2-19.4, H2-19.6).
    Particle(Hexen2ParticleError),
    /// Hexen II's `CL_ParseEffect: bad type` (H2-18.10).
    Effect(i32),
    /// Hexen II's `CL_SetupIntermission: Bad intermission number <n>` (H2-18.9).
    Intermission(i32),
    /// Hexen II's `SB_IntermissionOverlay: Intermission string #<n> not available
    /// (host_string_count: <count>)` (H2-24.5).
    IntermissionString {
        /// `cl.message_index`.
        index: usize,
        /// `host_string_count`.
        count: usize,
    },
}

impl core::fmt::Display for ParseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadMessage => write!(f, "CL_ParseServerMessage: Bad server message"),
            Self::LocalSound(n) => write!(f, "CL_ParseLocalSound: {n} > MAX_SOUNDS"),
            Self::Illegible(cmd) => {
                write!(f, "CL_ParseServerMessage: Illegible server message ({cmd})")
            }
            Self::Version(v) => write!(f, "Server returned version {v}, not 15 or 666 or 999"),
            Self::SoundNumber(n) => write!(f, "CL_ParseStartSoundPacket: {n} > MAX_SOUNDS"),
            Self::MaxClients(n) => write!(f, "Bad maxclients ({n}) from server"),
            Self::TooManyPrecaches => write!(f, "Server sent too many precaches"),
            Self::ModelNotFound(name) => write!(f, "Model {name} not found"),
            Self::EntityNumber(n) => write!(f, "CL_EntityNum: {n} is an invalid number"),
            Self::BadModel(n) => write!(f, "CL_ParseModel: bad modnum ({n})"),
            Self::BadColormap(n) => write!(f, "i >= cl.maxclients ({n})"),
            Self::TooManyStatics => write!(f, "Too many static entities"),
            Self::DemoTooLong => write!(f, "Demo message > MAX_MSGLEN"),
            Self::SoundEntity(n) => write!(f, "CL_ParseStartSoundPacket: ent = {n}"),
            Self::LightStyle(n) => write!(f, "svc_lightstyle > MAX_LIGHTSTYLES ({n})"),
            Self::Scoreboard(n) => write!(f, "CL_ParseServerMessage: slot {n} > MAX_SCOREBOARD"),
            Self::Signon(n, at) => write!(f, "Received signon {n} when at {at}"),
            Self::Stat(n) => write!(f, "svc_updatestat: {n} is invalid"),
            Self::TempEntity(n) => write!(f, "CL_ParseTEnt: bad type ({n})"),
            Self::PacketEntities => {
                write!(f, "CL_ParsePacketEntities: newindex == MAX_PACKET_ENTITIES")
            }
            Self::NotQuakeWorld => write!(f, "a QuakeWorld message for a client of another game"),
            Self::Predict(why) => write!(f, "{why}"),
            Self::ServerProtocol(v) => write!(
                f,
                "CL_ParseServerMessage: Server is protocol {v} instead of 19 or 20"
            ),
            Self::Particle(error) => write!(f, "{error}"),
            Self::Effect(n) => write!(f, "CL_ParseEffect: bad type ({n})"),
            Self::Intermission(n) => {
                write!(f, "CL_SetupIntermission: Bad intermission number {n}")
            }
            Self::IntermissionString { index, count } => write!(
                f,
                "SB_IntermissionOverlay: Intermission string #{index} not available \
                 (host_string_count: {count})"
            ),
        }
    }
}

impl core::error::Error for ParseError {}

/// A model's precache index, `cl.model_precache`'s (CLIENT-1.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelIndex(usize);

impl ModelIndex {
    /// No model: precache index 0.
    pub const NONE: Self = Self(0);

    /// Precache index `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// The precache index.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// Whether the scoreboard is shown, `+showscores` or `-showscores` (HUD-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scores {
    /// `+showscores`: the scoreboard over the bar.
    Shown,
    /// `-showscores`: the bar.
    Hidden,
}

/// A sound the client wants started, as `S_StartSound` is called (CLIENT-4.1, CLIENT-6.1).
#[derive(Clone, Debug, PartialEq)]
pub struct SoundStart {
    /// The entity, [`SoundEntity::TEMPORARY`] for a temporary entity's sound.
    pub entity: SoundEntity,
    /// The entity channel.
    pub channel: i32,
    /// The sound: a precache index, or a name the client precaches itself (CLIENT-6.1).
    pub sound: SoundRef,
    /// Where it is.
    pub origin: [f32; 3],
    /// Its volume, 0 to 1.
    pub volume: f32,
    /// Its attenuation.
    pub attenuation: f32,
}

/// Which sound a [`SoundStart`] names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundRef {
    /// An entry of the server's sound precache list.
    Index(usize),
    /// A name the client precaches itself, one of [`CLIENT_TENT_SOUNDS`].
    Name(&'static str),
}

/// How many of the last lines the player read [`Client::heard_since`] keeps (AGPLAY-2.12).
pub const HEARD_KEPT: usize = 32;

/// Where a line the player read was shown (AGPLAY-2.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// Printed to the console and its notify lines (`svc_print`).
    Console,
    /// Centred on the screen (`svc_centerprint`, the finale's text).
    Centre,
}

impl Shown {
    /// Its name, as the digest gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::Centre => "centre",
        }
    }
}

/// A line the player read: where it was shown and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeardLine {
    /// Where it was shown.
    pub shown: Shown,
    /// Its text as the message held it.
    pub text: Vec<u8>,
}

/// The bits of a printed byte plain text keeps: the top bit, which draws a character in the
/// other colour, is cleared (AGPLAY-2.12).
const ASCII: u8 = 0x7F;

/// The first bytes of a console print that colour the rest and are not printed (CON-1.2).
const COLOUR_MARKS: [u8; 2] = [1, 2];

/// The characters of the console font that draw a rule across a line: its left end, middle and
/// right end (AGPLAY-2.12).
const RULE: std::ops::RangeInclusive<u8> = 0x1D..=0x1F;

impl HeardLine {
    /// Its text as a player reads it (AGPLAY-2.12): a console print's first byte of 1 or 2
    /// dropped (CON-1.2), each byte's top bit cleared, a rule's characters as `-`, and every
    /// other byte below a space but a line's end dropped.
    #[must_use]
    pub fn plain(&self) -> String {
        let text = match (self.shown, self.text.split_first()) {
            (Shown::Console, Some((first, rest))) if COLOUR_MARKS.contains(first) => rest,
            _ => self.text.as_slice(),
        };
        plain_text(text)
    }
}

/// `text` as an agent reads it, its colour marks gone: each byte's top bit cleared, a rule's
/// characters as `-`, and every other byte below a space but a line's end dropped.
fn plain_text(text: &[u8]) -> String {
    let plain: Vec<u8> = text
        .iter()
        .map(|byte| byte & ASCII)
        .filter_map(|byte| match byte {
            b'\n' => Some(byte),
            _ if RULE.contains(&byte) => Some(b'-'),
            _ if byte < b' ' => None,
            _ => Some(byte),
        })
        .collect();
    String::from_utf8_lossy(&plain).into_owned()
}

/// How many of the last sounds the player heard [`Client::sounds_since`] keeps (AGPLAY-2.16).
pub const SOUNDS_KEPT: usize = 32;

/// A sound the client started that the player heard (AGPLAY-2.16).
#[derive(Clone, Debug, PartialEq)]
pub struct HeardSound {
    /// The entity it came from, [`SoundEntity::TEMPORARY`] for a temporary entity's.
    pub entity: SoundEntity,
    /// The sound's name, as the server precached it.
    pub name: String,
    /// Where it started.
    pub origin: [f32; 3],
    /// The volume the player heard it start at on each side.
    pub volumes: Volumes,
}

/// The last `KEPT` things the player heard or read, and how many there were in all.
#[derive(Clone, Debug)]
pub(crate) struct Recent<T, const KEPT: usize> {
    kept: std::collections::VecDeque<T>,
    count: u64,
}

impl<T, const KEPT: usize> Default for Recent<T, KEPT> {
    fn default() -> Self {
        Self {
            kept: std::collections::VecDeque::new(),
            count: 0,
        }
    }
}

impl<T, const KEPT: usize> Recent<T, KEPT> {
    /// Keeps `new`, the oldest let go when `KEPT` are kept.
    pub(crate) fn keep(&mut self, new: T) {
        if self.kept.len() >= KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(new);
        self.count = self.count.saturating_add(1);
    }

    /// Those kept after the first `since`, oldest first, and how many there were in all.
    pub(crate) fn since(&self, since: u64) -> (Vec<&T>, u64) {
        let new = usize::try_from(self.count.saturating_sub(since)).unwrap_or(usize::MAX);
        let skip = self.kept.len().saturating_sub(new);
        (self.kept.iter().skip(skip).collect(), self.count)
    }
}

/// The last [`HEARD_KEPT`] lines the player read (AGPLAY-2.12).
pub(crate) type Heard = Recent<HeardLine, HEARD_KEPT>;

impl Heard {
    pub(crate) fn read(&mut self, shown: Shown, text: &[u8]) {
        if text.is_empty() {
            return;
        }
        self.keep(HeardLine {
            shown,
            text: text.to_vec(),
        });
    }
}

/// The sounds the player heard (AGPLAY-2.16), the names the server precached and the listener
/// the last frame drawn left (`S_Update`).
#[derive(Clone, Debug, Default)]
struct Sounds {
    heard: Recent<HeardSound, SOUNDS_KEPT>,
    /// How many were heard before the level.
    before_level: u64,
    names: Vec<String>,
    listener: Listener,
}

impl Sounds {
    /// Keeps the sound `start` starts when the player at `viewentity` hears it, its volumes
    /// those `S_StartSound` gives it (SND-2.3).
    fn start(&mut self, viewentity: usize, start: &SoundStart) {
        let name = match start.sound {
            // `cl.sound_precache` begins with an empty sound 0 (CLIENT-1.5).
            SoundRef::Index(index) => index
                .checked_sub(1)
                .and_then(|at| self.names.get(at))
                .cloned(),
            SoundRef::Name(name) => Some(name.to_owned()),
        };
        let Some(name) = name else {
            return;
        };
        let view = SoundEntity::new(i32::try_from(viewentity).unwrap_or(i32::MAX));
        let volumes = self.listener.hears(
            view,
            (start.entity, start.origin),
            (start.volume, start.attenuation),
        );
        if volumes != Volumes::SILENT {
            self.heard.keep(HeardSound {
                entity: start.entity,
                name,
                origin: start.origin,
                volumes,
            });
        }
    }
}

/// What a message told the client that someone else acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// `svc_print`: text for the console.
    Print(Vec<u8>),
    /// `svc_stufftext`: text for the command buffer.
    StuffText(Vec<u8>),
    /// `svc_centerprint`, and the finale's and cutscene's text (HUD-3).
    CenterPrint(Vec<u8>),
    /// A sound to start (CLIENT-4.1, CLIENT-6.1).
    Sound(SoundStart),
    /// `svc_stopsound`: the entity and channel (SND-2.6).
    StopSound {
        /// The entity.
        entity: SoundEntity,
        /// The channel.
        channel: i32,
    },
    /// `svc_localsound` (RRE-2.2): the sound precache index to play on the view entity at
    /// full volume, `S_LocalSound` (SND-2.7).
    LocalSound(usize),
    /// `svc_spawnstaticsound` (CLIENT-4.2): the origin, the sound index, the volume byte
    /// and the attenuation byte, for SND-4.1.
    StaticSound {
        /// Where it is.
        origin: [f32; 3],
        /// The sound precache index.
        sound: usize,
        /// The volume byte.
        volume: i32,
        /// The attenuation byte.
        attenuation: i32,
    },
    /// `svc_serverinfo` read: a new map, with the model and sound names in precache order
    /// from index 1 (CLIENT-1.1).
    NewMap {
        /// The level name the server printed.
        level: Vec<u8>,
        /// The model names.
        models: Vec<String>,
        /// The sound names.
        sounds: Vec<String>,
    },
    /// `svc_signonnum`: the stage the server reached; the host answers it (CLIENT-1.5).
    Signon(i32),
    /// `svc_disconnect`.
    Disconnect,
    /// `S_StopAllSounds (true);`: the host stops every sound, as `CL_Disconnect` (CLIENT-1.10,
    /// QW-21.13) and QuakeWorld's `changing` and `reconnect` (QW-22.6) ask.
    StopAllSounds,
    /// `svc_cdtrack`: the track and the loop track (RRE-3).
    CdTrack {
        /// The track.
        track: i32,
        /// The loop track.
        loop_track: i32,
    },
    /// `svc_setpause`.
    Pause(bool),
    /// `svc_sellscreen`.
    SellScreen,
    /// A string command the client sends its server, `clc_stringcmd` (QW-14.2): QuakeWorld's
    /// signon answers and the `cmd` of stuffed text.
    ServerCommand(Vec<u8>),
    /// `Host_WriteConfiguration`: the host writes its configuration, as QuakeWorld's
    /// `CL_ParseServerData` asks before a new game directory (QW-24.6).
    WriteConfiguration,
    /// Hexen II's `svc_sound_update_pos`, `S_UpdateSoundPos` (H2-18.6): the sound playing on
    /// the entity's channel moves to the origin.
    SoundPosition {
        /// The entity.
        entity: SoundEntity,
        /// The channel.
        channel: i32,
        /// Where the sound is now.
        origin: [f32; 3],
    },
    /// Hexen II's `svc_midi_name` (H2-18.9): the music to play, `BGM_PlayMIDIorMusic`.
    Music(Vec<u8>),
    /// QuakeWorld's `snap` in stuffed text, which the server's `snap` stuffs as `cmd snap`:
    /// the host takes a picture of the screen for `SCR_RSShot_f` when
    /// [`Client::remote_screenshot_wanted`] (QW-18.1, QW-18.4).
    RemoteScreenshot,
}

/// The eye's offsets, which V_RenderView zeroes in multiplayer (VIEW-6.1).
const OFFSET_SETTINGS: [&str; 3] = ["scr_ofsx", "scr_ofsy", "scr_ofsz"];
/// `v_cshift`'s word that is the percent, `Cmd_Argv(4)` (VIEW-4.9).
const SHIFT_PERCENT_WORD: usize = 4;
/// `v_cshift`'s words that are the colour, `Cmd_Argv(1)` to `Cmd_Argv(3)` (VIEW-4.9).
const SHIFT_COLOR_WORDS: [usize; 3] = [1, 2, 3];

/// What is drawn over the view this frame (HUD-1 to HUD-6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    /// The status bar, the inventory and the frag list, or the scoreboard (HUD-1, HUD-2.1).
    pub bar: Vec<Placed>,
    /// The intermission, deathmatch or finale overlay (HUD-2.2, HUD-2.3).
    pub overlay: Vec<Placed>,
    /// The centre print's characters, placed in the host's layout (HUD-3, REND-13.11).
    pub center: Vec<Placed>,
    /// Where the bar is drawn: centred, across the screen in deathmatch (HUD-1), or
    /// QuakeWorld's in the layer's own coordinates (QW-16.1).
    pub bar_layout: BarLayout,
    /// The console or its notify lines, drawn after the bar (CON-2, CON-3).
    pub console: Vec<Placed>,
    /// The menu, drawn last.
    pub menu: Vec<Placed>,
    /// The crosshair's settings and whose `view.c` places it, when the screen draws it: not
    /// over the intermission's or the finale's overlay (VIEW-6.3).
    pub crosshair: Option<(CrosshairSettings, Dialect)>,
    /// The view size the view rectangle is made for (VIEW-6.4).
    pub view_size: ViewSize,
    /// The pictures `SCR_UpdateScreen` draws over the view, in its order (VIEW-7).
    pub screen: Vec<ScreenPic>,
    /// QuakeWorld's net graph, drawn after the backtile (QW-17).
    pub net_graph: Vec<Placed>,
}

impl Hud {
    /// The console or its notify lines drawn over this frame; a console filling the screen
    /// leaves no bar, `Sbar_Draw`'s "`if (scr_con_current == vid.height) return; // console is
    /// full screen`" (HUD-1.1, QW-16.1).
    pub fn set_console(&mut self, console: Vec<Placed>) {
        let full = console.iter().any(|placed| {
            matches!(placed.item, HudItem::ConsoleBack { lines, height, .. } if lines == height)
        });
        if full {
            self.bar.clear();
        }
        self.console = console;
    }
}

/// Where the status bar is drawn and how much of the screen it leaves the view (HUD-1,
/// QW-16.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarLayout {
    /// Quake's, centred on a screen wider than 320.
    #[default]
    Centred,
    /// Quake's in deathmatch, from the screen's left.
    Across,
    /// QuakeWorld's `sbar.c`, its items placed on the 2D layer itself, solid or heads-up.
    QuakeWorld(Sbar),
    /// Hexen II's `sbar.c`, its items placed on the 2D layer itself, which leaves the view
    /// "`sb_lines = 36`" below size 110 (H2-23.3).
    Hexen2,
}

impl BarLayout {
    /// Whether the view fills the screen with the bar's pieces over it, QuakeWorld's
    /// `SCR_CalcRefdef` "`if (!cl_sbar.value && full) h = vid.height;`" (QW-16.1).
    #[must_use]
    pub const fn heads_up(self) -> bool {
        match self {
            Self::QuakeWorld(Sbar::HeadsUp) => true,
            Self::Centred | Self::Across | Self::QuakeWorld(Sbar::Solid) | Self::Hexen2 => false,
        }
    }
}

/// One scoreboard entry, `scoreboard_t` (CLIENT-1.4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Score {
    /// The player's name.
    pub name: Vec<u8>,
    /// The frags.
    pub frags: i32,
    /// The colours byte: shirt high, trousers low (CLIENT-1.6).
    pub colors: i32,
}

/// One player's row of the frags list (AGPLAY-2.18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The player's name.
    pub name: Vec<u8>,
    /// The frags.
    pub frags: i32,
    /// Whose row it is.
    pub whose: Whose,
}

impl Standing {
    /// The name in plain characters, as [`HeardLine::plain`] writes a line.
    #[must_use]
    pub fn plain_name(&self) -> String {
        plain_text(&self.name)
    }
}

/// Whose row of the frags list, which the bar brackets for the player's own (HUD-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The client's own player's.
    Own,
    /// Another player's.
    Another,
}

/// A dynamic light, `dlight_t` (CLIENT-5.7).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct DLight {
    origin: [f32; 3],
    radius: f32,
    die: f32,
    decay: f32,
    minlight: f32,
    key: i32,
    color: [f32; 3],
    kind: LightKind,
}

/// A beam, `beam_t` (CLIENT-6.2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Beam {
    entity: i32,
    /// The beam model as a [`CLIENT_BEAM_MODELS`] index plus 1, 0 for none.
    model: usize,
    endtime: f32,
    start: [f32; 3],
    end: [f32; 3],
}

/// The mission packs the client plays Quake with (CLIENT-3.2, CLIENT-3.4): neither, or either mission pack
/// or both, id's `standard_quake`, `hipnotic` and `rogue`. A mission pack's server sends the
/// active weapon as a bit number, and its status bar has its own branches (HUD-4, HUD-5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MissionPacks {
    /// `standard_quake`: neither mission pack.
    #[default]
    Standard,
    /// `hipnotic` alone.
    Hipnotic,
    /// `rogue` alone.
    Rogue,
    /// `hipnotic` and `rogue` both, as `-hipnotic -rogue` sets them: each pack's branches run.
    HipnoticRogue,
}

/// One of the two mission packs, which id's engine turns on with a flag of its own
/// (CLIENT-3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionPack {
    /// Hipnotic's *Scourge of Armagon*, `-hipnotic`.
    Hipnotic,
    /// Rogue's *Dissolution of Eternity*, `-rogue`.
    Rogue,
}

/// The game directories that turn a mission pack's flag on, Ironwail's `COM_AddGameDirectory`
/// (CLIENT-3.4): "quakespasm enables mission pack flags automatically, so e.g. -game rogue
/// works without breaking the hud".
const MISSION_PACK_DIRS: [(&str, MissionPack); 3] = [
    ("rogue", MissionPack::Rogue),
    ("hipnotic", MissionPack::Hipnotic),
    ("quoth", MissionPack::Hipnotic),
];

impl MissionPacks {
    /// The game of a filesystem whose game directories after `id1` are `names` (FS-1.13): each
    /// named `hipnotic` or `quoth` turns Hipnotic's flag on and each named `rogue` Rogue's, in
    /// any letter case; any other name neither. `-hipnotic` and `-rogue` add their directories,
    /// so their flags come with them. Ironwail's `COM_AddGameDirectory`; implements CLIENT-3.4.
    #[must_use]
    pub fn for_game_dirs<S: AsRef<str>>(names: &[S]) -> Self {
        let mut game = Self::Standard;
        for name in names {
            let pack = MISSION_PACK_DIRS
                .iter()
                .find(|(dir, _)| name.as_ref().eq_ignore_ascii_case(dir));
            if let Some(&(_, pack)) = pack {
                game = game.with(pack);
            }
        }
        game
    }

    /// This game with `pack` turned on as well, as setting its flag does (CLIENT-3.4).
    #[must_use]
    pub const fn with(self, pack: MissionPack) -> Self {
        match (self, pack) {
            (Self::Standard | Self::Hipnotic, MissionPack::Hipnotic) => Self::Hipnotic,
            (Self::Standard | Self::Rogue, MissionPack::Rogue) => Self::Rogue,
            (Self::Rogue | Self::HipnoticRogue, MissionPack::Hipnotic)
            | (Self::Hipnotic | Self::HipnoticRogue, MissionPack::Rogue) => Self::HipnoticRogue,
        }
    }

    /// Whether `pack`'s flag is set (HUD-4, HUD-5).
    #[must_use]
    pub const fn has(self, pack: MissionPack) -> bool {
        match (self, pack) {
            (Self::Hipnotic | Self::HipnoticRogue, MissionPack::Hipnotic)
            | (Self::Rogue | Self::HipnoticRogue, MissionPack::Rogue) => true,
            (Self::Standard | Self::Rogue, MissionPack::Hipnotic)
            | (Self::Standard | Self::Hipnotic, MissionPack::Rogue) => false,
        }
    }

    /// How the server of this game sends the weapon (NET-4.4): as item bits in standard Quake,
    /// as a bit number with either pack, since both clear `standard_quake`.
    #[must_use]
    pub const fn server(self) -> GameKind {
        match self {
            Self::Standard => GameKind::Standard,
            Self::Hipnotic | Self::Rogue | Self::HipnoticRogue => GameKind::MissionPack,
        }
    }
}

/// Whether the client interpolates animation and stepping moves (CLIENT-7): the FitzQuake
/// lineage's `r_lerpmodels` and `r_lerpmove`, on by default under ADR-0012.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LerpSettings {
    /// `r_lerpmodels`.
    pub models: bool,
    /// `r_lerpmove`.
    pub moves: bool,
}

impl Default for LerpSettings {
    fn default() -> Self {
        Self {
            models: true,
            moves: true,
        }
    }
}

/// The client's state, `client_state_t` and the arrays beside it (CLIENT-1 to CLIENT-7). A
/// clone is the client as an agent's checkpoint keeps it (AGPLAY-3.5).
#[derive(Clone, Debug)]
pub struct Client {
    game: MissionPacks,
    lerp: LerpSettings,
    /// `cl.time` and `cl.oldtime` (CLIENT-5.1).
    time: f32,
    oldtime: f32,
    /// `host_frametime`, the host's frame, which the view's kicks, drift, lag and fades
    /// count (VIEW-3.2, VIEW-2.2, VIEW-3.5, VIEW-4.5).
    host_frametime: f32,
    /// `realtime`, the host's clock, which an intermission with no server counts (H2-27.6).
    realtime: f64,
    /// `cl.viewent`'s origin as the last scene placed it, before the dead, invisible or
    /// spectating view hid its model; `None` with no view model (H2-17.8).
    view_model_origin: Option<[f32; 3]>,
    /// Hexen II's `cl.light_level`: the light at the view model, which each move sends
    /// (H2-17.6, H2-17.8).
    light_level: u8,
    /// `cl.mtime` (CLIENT-1.4).
    mtime: [f32; 2],
    /// `cl.mvelocity` and `cl.velocity` (CLIENT-3.1, CLIENT-5.3).
    mvelocity: [[f32; 3]; 2],
    velocity: [f32; 3],
    /// `cl.viewangles`.
    viewangles: [f32; 3],
    viewheight: f32,
    idealpitch: f32,
    punchangle: [f32; 3],
    items: i32,
    item_gettime: [f32; 32],
    onground: Footing,
    inwater: bool,
    stats: [i32; CLIENT_MAX_STATS],
    maxclients: usize,
    gametype: i32,
    levelname: Vec<u8>,
    models: Vec<Option<ModelInfo>>,
    model_names: Vec<String>,
    sound_count: usize,
    viewentity: usize,
    lightstyles: Vec<Vec<u8>>,
    scores: Vec<Score>,
    entities: Vec<Entity>,
    statics: Vec<Entity>,
    /// The limits it keeps to (CLIENT-8).
    limits: ClientLimits,
    dlights: Vec<DLight>,
    /// Where an impossible light index would land, never read.
    spare_light: DLight,
    beams: Vec<Beam>,
    particles: Particles,
    view: ViewState,
    view_settings: ViewSettings,
    /// The `screen.c` and `console.c` settings (VIEW-7.1).
    screen_settings: ScreenSettings,
    /// The screen's clock and counts (VIEW-7).
    screen: ScreenState,
    /// `scr_drawloading` (VIEW-7.7).
    plaque: Plaque,
    signon: i32,
    /// A playing demo's view angles and pace (CLIENT-10.6), none while none plays.
    playback: Option<demo::Playback>,
    intermission: i32,
    completed_time: f32,
    paused: bool,
    /// `r_refdef` as the view last built it, which stands while paused (VIEW-3.9).
    held_view: Refdef,
    cdtrack: (i32, i32),
    /// The frame's visible entities and the temporary entities (CLIENT-5.6, CLIENT-6.4).
    visedicts: Vec<SceneEntity>,
    /// The weapon's lerp state (CLIENT-7.3).
    weapon: Entity,
    /// `sv_gravity` for the particles (PART-3.1).
    gravity: f32,
    /// The command's `forwardmove`, for the pitch drift (VIEW-2.2).
    forwardmove: f32,
    /// The centre print (HUD-3).
    center: CenterPrint,
    /// The last lines printed to the console or centred on the screen (AGPLAY-2.12).
    heard: Heard,
    /// The sounds the player heard, and what they are heard by (AGPLAY-2.16).
    sounds: Sounds,
    /// The 2D layout the host draws in (REND-13.10).
    layout: Layout,
    /// `+showscores` (HUD-1.1).
    showscores: Scores,
    /// QuakeWorld's `+showteamscores` (QW-16.8).
    showteamscores: Scores,
    /// The server's `teamplay`, which Rogue's face reads (HUD-5.4).
    teamplay: f32,
    /// `cl.protocol` and `cl.protocolflags`, from the serverinfo (CLIENT-9.1).
    protocol: Protocol,
    /// Its game's own state, fixed when it is made: QuakeWorld's (QW-14), Hexen II's (H2-18),
    /// or none for Quake's.
    state: GameState,
    /// QuakeSpasm's `dev_stats` and `dev_peakstats` (VIEW-7.10).
    dev: DevStats,
    /// The warnings the counts gave since the last frame's events (VIEW-7.13).
    dev_warnings: Vec<Vec<u8>>,
    /// The world's tree and brush models, which a Quake client's static entities take their
    /// efrags in (VIEW-7.12); a QuakeWorld client's are its own.
    world: Option<Collision>,
    /// The efrags the static entities take, `cl.num_efrags`, found again once a static entity
    /// or the world changes (VIEW-7.12).
    efrags: Option<i32>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(MissionPacks::Standard)
    }
}

impl Client {
    /// A client with nothing connected, `CL_ClearState` (CLIENT-1.1).
    #[must_use]
    pub fn new(game: MissionPacks) -> Self {
        Self::with_limits(game, ClientLimits::default())
    }

    /// A client of `game` keeping to `limits` (CLIENT-8).
    #[must_use]
    pub fn with_limits(game: MissionPacks, limits: ClientLimits) -> Self {
        Self {
            game,
            limits,
            lerp: LerpSettings::default(),
            time: 0.0,
            oldtime: 0.0,
            host_frametime: 0.0,
            realtime: 0.0,
            view_model_origin: None,
            light_level: 0,
            mtime: [0.0; 2],
            mvelocity: [[0.0; AXES]; 2],
            velocity: [0.0; AXES],
            viewangles: [0.0; AXES],
            viewheight: CLIENT_DEFAULT_VIEWHEIGHT,
            idealpitch: 0.0,
            punchangle: [0.0; AXES],
            items: 0,
            item_gettime: [0.0; ITEM_TIMES],
            onground: Footing::InAir,
            inwater: false,
            stats: [0; CLIENT_MAX_STATS],
            maxclients: 0,
            gametype: 0,
            levelname: Vec::new(),
            models: Vec::new(),
            model_names: vec![String::new()],
            sound_count: 0,
            viewentity: 0,
            lightstyles: vec![Vec::new(); CLIENT_MAX_LIGHTSTYLES],
            scores: Vec::new(),
            entities: Vec::new(),
            statics: Vec::new(),
            dlights: vec![DLight::default(); limits.dlights.max(1)],
            spare_light: DLight::default(),
            beams: vec![Beam::default(); limits.beams],
            particles: Particles::default(),
            view: ViewState::default(),
            view_settings: ViewSettings::default(),
            screen_settings: ScreenSettings::default(),
            screen: ScreenState::default(),
            plaque: Plaque::Hidden,
            signon: 0,
            playback: None,
            intermission: 0,
            completed_time: 0.0,
            paused: false,
            held_view: Refdef::default(),
            cdtrack: (0, 0),
            visedicts: Vec::new(),
            weapon: Entity::new(),
            protocol: Protocol::NETQUAKE,
            gravity: PART_GRAVITY,
            forwardmove: 0.0,
            center: CenterPrint::default(),
            heard: Heard::default(),
            sounds: Sounds::default(),
            layout: Layout::GlQuake,
            showscores: Scores::Hidden,
            showteamscores: Scores::Hidden,
            teamplay: 0.0,
            state: GameState::Quake,
            dev: DevStats::default(),
            dev_warnings: Vec::new(),
            world: None,
            efrags: None,
        }
    }

    /// `CL_ClearState`: every slot, light, style, temporary entity and beam zeroed
    /// (CLIENT-1.1); the particles cleared as a new map does (PART-1.1).
    fn clear_state(&mut self) {
        let game = self.game;
        let lerp = self.lerp;
        let view_settings = self.view_settings;
        let screen_settings = self.screen_settings;
        let layout = self.layout;
        let screen = self.screen;
        let view = self.view.cleared();
        let host_frametime = self.host_frametime;
        let realtime = self.realtime;
        let gravity = self.gravity;
        let teamplay = self.teamplay;
        // `sb_showscores` and `sb_showteamscores` are `sbar.c`'s, not `cl`'s.
        let scores = (self.showscores, self.showteamscores);
        let dev_warnings = core::mem::take(&mut self.dev_warnings);
        // AGPLAY-2.12: the lines read are the client's run's, which an agent reads across levels.
        let heard = core::mem::take(&mut self.heard);
        // AGPLAY-2.16: so are the sounds heard; the listener is `S_Update`'s, not `cl`'s.
        let mut sounds = core::mem::take(&mut self.sounds);
        sounds.before_level = sounds.heard.count;
        // CLIENT-10.6: that a demo plays is the client's whole run's, `cls.demoplayback`; the
        // angles of its messages are the cleared state's, `cl.mviewangles`.
        let playback = self.playback.map(|playback| demo::Playback {
            mviewangles: [demo::DEMO_NO_ANGLES; 2],
            pace: playback.pace,
            hold: playback.hold,
        });
        *self = Self::with_limits(game, self.limits);
        self.playback = playback;
        self.lerp = lerp;
        self.view_settings = view_settings;
        self.screen_settings = screen_settings;
        self.layout = layout;
        self.screen = screen;
        self.view = view;
        self.host_frametime = host_frametime;
        self.realtime = realtime;
        self.gravity = gravity;
        self.teamplay = teamplay;
        (self.showscores, self.showteamscores) = scores;
        self.dev_warnings = dev_warnings;
        self.heard = heard;
        self.sounds = sounds;
        self.particles.clear();
    }

    /// A new client of the server this one plays on, which has read nothing: of the same game,
    /// and a QuakeWorld client for the same map when this one is one (QW-14).
    #[must_use]
    pub fn for_same_server(&self) -> Self {
        match &self.state {
            GameState::QuakeWorld(qw) => {
                let mut client = Self::quake_world(self.game, qw.map_check(), qw.qport());
                if let Some(new) = match &mut client.state {
                    GameState::QuakeWorld(state) => Some(&mut **state),
                    GameState::Quake | GameState::Hexen2(_) => None,
                } {
                    new.share_files(qw);
                }
                client
            }
            GameState::Hexen2(h2) => Self::hexen2(h2.edition(), h2.mission_pack()),
            GameState::Quake => Self::new(self.game),
        }
    }

    /// The game it plays (CLIENT-3.4), which a client made for the same server takes.
    #[must_use]
    pub const fn game(&self) -> MissionPacks {
        self.game
    }

    /// Changes the interpolation settings.
    pub const fn set_lerp(&mut self, lerp: LerpSettings) {
        self.lerp = lerp;
    }

    /// Changes how the next centre print is kept, as `scr_usekfont` says (RRE-5.2).
    pub const fn set_center_wrap(&mut self, wrap: CenterWrap) {
        self.center.set_wrap(wrap);
    }

    /// Changes the view settings (VIEW-6.2): bounded as `SCR_CalcRefdef` bounds them, and in
    /// Quake with more than one client the eye's offsets zeroed, "`// don't allow cheats in
    /// multiplayer`" (VIEW-6.1). Each setting moved is returned with its value, for the host to
    /// set as `Cvar_Set` does.
    #[must_use]
    pub fn set_view_settings(&mut self, mut settings: ViewSettings) -> Vec<(&'static str, f32)> {
        let mut moved = settings.bound(
            if match &self.state {
                GameState::Hexen2(_) => true,
                GameState::Quake | GameState::QuakeWorld(_) => false,
            } {
                RefdefBounds::Hexen2
            } else {
                RefdefBounds::Quake
            },
        );
        if match &self.state {
            GameState::QuakeWorld(_) => false,
            GameState::Quake | GameState::Hexen2(_) => true,
        } && self.maxclients > 1
        {
            for (name, offset) in OFFSET_SETTINGS.into_iter().zip(&mut settings.offsets) {
                if *offset != 0.0 {
                    *offset = 0.0;
                    moved.push((name, 0.0));
                }
            }
        }
        self.view_settings = settings;
        moved
    }

    /// The view settings.
    #[must_use]
    pub const fn view_settings(&self) -> &ViewSettings {
        &self.view_settings
    }

    /// `sv_gravity`, which the particles fall by (PART-3.1).
    pub const fn set_gravity(&mut self, gravity: f32) {
        self.gravity = gravity;
    }

    /// The command's forward move, for the pitch drift (VIEW-2.2).
    pub const fn set_forwardmove(&mut self, forwardmove: f32) {
        self.forwardmove = forwardmove;
    }

    /// `+showscores` and `-showscores` (HUD-1.1).
    pub const fn set_showscores(&mut self, scores: Scores) {
        self.showscores = scores;
    }

    /// QuakeWorld's `+showteamscores` and `-showteamscores`, `Sbar_ShowTeamScores` and
    /// `Sbar_DontShowTeamScores` (QW-16.8).
    pub const fn set_showteamscores(&mut self, scores: Scores) {
        self.showteamscores = scores;
    }

    /// The server's `teamplay` setting, which id's status bar reads from the server's
    /// variable: Rogue draws its team colours in teams 4 to 6 (HUD-5.4).
    pub const fn set_teamplay(&mut self, teamplay: f32) {
        self.teamplay = teamplay;
    }

    /// Hexen II's `SCR_UpdateScreen` past the view (H2-23, H2-24), for keys going to `dest`;
    /// `None` for another game's client. In an intermission, `SB_IntermissionOverlay`, and
    /// the next intermission once a screen has lasted; else the centre print while the keys
    /// are the game's, `Sbar_Draw`, the plaque and the objectives.
    fn hexen2_hud(&mut self, screen: [i32; 2], dest: KeyDest) -> Option<Hexen2Hud> {
        let viewsize = float_to_int(self.view_settings.viewsize);
        let hexen2 = match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }?;
        // "`if (cl.intermission_flags & INTERMISSION_NOT_CONNECTED) elapsed = (realtime -
        // cl.completed_time) * 20; else elapsed = (cl.time - cl.completed_time) * 20;`"
        // (H2-27.6).
        let since = match hexen2.intermission() {
            Some(screen) if screen.flags & hexen2::NOT_CONNECTED != 0 => {
                double_to_float(self.realtime - f64::from(self.completed_time))
            }
            _ => self.time - self.completed_time,
        };
        // H2-24.6: the intro's centre print is a plaque at the bottom.
        let center = match (dest, self.center.showing(), hexen2.intro()) {
            (KeyDest::Game, Some(text), Intro::Absent) => {
                Hexen2Screen { screen }.center_string(text)
            }
            (KeyDest::Game, Some(text), Intro::Playing) => {
                Hexen2Screen { screen }.bottom_plaque(text)
            }
            _ => Vec::new(),
        };
        let frame = BarFrame {
            screen,
            time: self.time,
            frametime: self.host_frametime,
            gametype: self.gametype,
            scores: self.scores.get(..self.maxclients).unwrap_or(&self.scores),
            viewentity: self.viewentity,
            viewsize,
            intermission: self.intermission,
        };
        if self.intermission != 0 {
            hexen2.resize_bar(viewsize, self.intermission);
            let (overlay, next) = hexen2.intermission_overlay(&frame, since);
            if let Some(number) = next.and_then(|next| hexen2.next_intermission(next)) {
                self.intermission = number;
                self.completed_time = self.time;
            }
            return Some(Hexen2Hud {
                bar: Vec::new(),
                overlay,
                center: Vec::new(),
            });
        }
        let mut bar = hexen2.status_bar(&frame);
        bar.extend(hexen2.plaques(screen));
        Some(Hexen2Hud {
            bar,
            overlay: Vec::new(),
            center,
        })
    }

    /// The entities the latest message sent the client, with a model (AGPLAY-2.6): Quake's
    /// updated by it, Hexen II's updated by it or kept by its frames (`BE_ON`, H2-20.1), the
    /// world left out, and QuakeWorld's players and packet entities of the packet last read.
    #[must_use]
    pub fn sent_entities(&self) -> Vec<SentEntity> {
        let kept = |i: usize| match &self.state {
            GameState::Hexen2(hexen2) => hexen2.kept(i),
            GameState::Quake | GameState::QuakeWorld(_) => false,
        };
        match &self.state {
            GameState::QuakeWorld(quake_world) => quake_world.sent_entities(),
            GameState::Quake | GameState::Hexen2(_) => (0..)
                .zip(&self.entities)
                .skip(1)
                .filter(|(number, entity)| {
                    entity.model != 0
                        && (entity.msgtime.to_bits() == self.mtime[0].to_bits() || kept(*number))
                })
                .map(|(number, entity)| SentEntity {
                    number,
                    origin: entity.msg_origins[0],
                    model: ModelIndex::new(entity.model),
                    frame: entity.frame,
                })
                .collect(),
        }
    }

    /// What Quake's status bar reads, with `lines` of it shown.
    fn bar_input(&self, lines: i32) -> HudInput<'_> {
        HudInput {
            time: self.time,
            items: self.items,
            item_gettime: &self.item_gettime,
            stats: &self.stats,
            faceanimtime: self.view.faceanimtime,
            maxclients: self.maxclients,
            gametype: self.gametype,
            scores: &self.scores,
            viewentity: self.viewentity,
            levelname: &self.levelname,
            intermission: self.intermission,
            completed_time: self.completed_time,
            showscores: self.showscores,
            lines,
            game: self.game,
            teamplay: self.teamplay,
        }
    }

    /// What the status bar shows of the player (AGPLAY-2.4): Hexen II's top bar's numbers, or
    /// Quake's and QuakeWorld's, which read the same stats.
    #[must_use]
    pub fn reading(&self) -> PlayerReading {
        match &self.state {
            GameState::Hexen2(hexen2) => PlayerReading::Hexen2(hexen2.bar_reading()),
            GameState::Quake | GameState::QuakeWorld(_) => {
                PlayerReading::Quake(self.bar_input(0).reading())
            }
        }
    }

    /// The status bar, the overlays and the centre print for this frame (HUD-1 to HUD-6),
    /// laid out on `screen`, the 2D layer's width and height in pixels it is drawn on, as
    /// `SCR_UpdateScreen` picks them by the intermission and whether `dest`, where the keys
    /// go, is the game (HUD-6.1).
    #[must_use]
    pub fn hud(&mut self, screen: [i32; 2], dest: KeyDest) -> Hud {
        let [_, height] = screen;
        let plaque = core::mem::take(&mut self.plaque);
        // VIEW-7.8: the view is drawn before every branch of the screen.
        self.screen.render();
        // VIEW-6.4: `SCR_CalcRefdef`'s view size, which the bar's rows follow.
        let view_size = if self.intermission == 0 {
            ViewSize::Playing(self.view_settings.viewsize)
        } else {
            ViewSize::Intermission(self.view_settings.viewsize)
        };
        // QW-16: QuakeWorld's `sbar.c` in place of Quake's, for the branch of `SCR_UpdateScreen`
        // the keys and the intermission take.
        // QW-17.1: the net graph after `SCR_TileClear`, before every branch.
        let net_graph = self.quakeworld_net_graph(screen, view_size.bar_lines());
        let quake_world = self.quakeworld_bar(screen, dest);
        let hexen2_hud = self.hexen2_hud(screen, dest);
        let bar_layout = match &quake_world {
            Some((sbar, _, _)) => BarLayout::QuakeWorld(*sbar),
            None if hexen2_hud.is_some() => BarLayout::Hexen2,
            None if self.gametype == HUD_GAME_DEATHMATCH => BarLayout::Across,
            None => BarLayout::Centred,
        };
        let input = self.bar_input(view_size.bar_lines());
        let center = || {
            self.center.place(
                (self.time, self.center_mode()),
                self.layout,
                screen,
                self.screen_settings.printspeed,
                self.view_settings.crosshair.crosshair,
            )
        };
        let dialect = self.dialect();
        // `SCR_UpdateScreen`: the crosshair in the branch after the intermission's and the
        // finale's, each only while the keys are the game's.
        // H2-24: Hexen II's crosshair and screen pictures are its ordinary branch's, in no
        // intermission.
        let ordinary = match (dest, self.intermission, &hexen2_hud) {
            (_, 0, Some(_)) => Branch::Ordinary,
            (_, _, Some(_))
            | (KeyDest::Game, INTERMISSION_LEVEL_END | INTERMISSION_FINALE, None) => {
                Branch::Intermission
            }
            _ => Branch::Ordinary,
        };
        // H2-25.14: "`if (crosshair.integer && !cls.demoplayback)`".
        let playback_hides_crosshair = match dialect {
            Dialect::Hexen2 => self.playback.is_some(),
            Dialect::Quake | Dialect::QuakeWorld => false,
        };
        let crosshair = match ordinary {
            Branch::Intermission => None,
            Branch::Ordinary if playback_hides_crosshair => None,
            Branch::Ordinary => Some((self.view_settings.crosshair, dialect)),
        };
        let quake_bar = |input: &HudInput<'_>| match &hexen2_hud {
            Some(hud) => hud.bar.clone(),
            None => input.status_bar(height),
        };
        let (bar, overlay, center) = match (dest, self.intermission, quake_world) {
            (_, _, None) if hexen2_hud.is_some() => hexen2_hud
                .clone()
                .map_or_default(|hud| (hud.bar, hud.overlay, hud.center)),
            // QW-16.10: QuakeWorld's screen has no cutscene's branch.
            (KeyDest::Game, INTERMISSION_LEVEL_END, Some((_, bar, overlay))) => {
                (bar, overlay, Vec::new())
            }
            (KeyDest::Game, _, Some((_, bar, overlay))) => (bar, overlay, center()),
            (KeyDest::Console | KeyDest::Menu, _, Some((_, bar, overlay))) => {
                (bar, overlay, Vec::new())
            }
            (KeyDest::Game, INTERMISSION_LEVEL_END, None) => {
                (Vec::new(), input.intermission_overlay(), Vec::new())
            }
            (KeyDest::Game, INTERMISSION_FINALE, None) => {
                (Vec::new(), input.intermission_overlay(), center())
            }
            (KeyDest::Game, INTERMISSION_CUTSCENE, None) => (Vec::new(), Vec::new(), center()),
            (KeyDest::Game, _, None) => (input.status_bar(height), Vec::new(), center()),
            (KeyDest::Console | KeyDest::Menu, _, None) => {
                (input.status_bar(height), Vec::new(), Vec::new())
            }
        };
        // VIEW-7.7: "`else if (scr_drawloading) { SCR_DrawLoading (); Sbar_Draw (); }`", a
        // screen drawn within the command, before the host's frame counts.
        if plaque == Plaque::Shown {
            return Hud {
                bar: quake_bar(&input),
                overlay: Vec::new(),
                center: Vec::new(),
                bar_layout,
                console: Vec::new(),
                menu: Vec::new(),
                crosshair: None,
                view_size,
                screen: vec![ScreenPic::Loading],
                net_graph,
            };
        }
        // VIEW-7: the ordinary branch's pictures, then QuakeWorld's `fps_count++` after the
        // screen.
        let pics = match ordinary {
            Branch::Intermission => Vec::new(),
            Branch::Ordinary => {
                let frame = ScreenFrame {
                    frametime: self.host_frametime,
                    link: match &self.state {
                        GameState::QuakeWorld(qw) => Link::QuakeWorld {
                            unacknowledged: qw.unacknowledged(),
                        },
                        GameState::Quake | GameState::Hexen2(_) => Link::Quake,
                    },
                    // QW-26.5: QuakeWorld's "`if (cls.demoplayback) return;`".
                    source: if self.playback.is_some() || self.quakeworld_demo_playing() {
                        Source::Demo
                    } else {
                        Source::Server
                    },
                    pause: if self.paused {
                        Pause::Paused
                    } else {
                        Pause::Running
                    },
                    layout: self.layout,
                    time: f64::from(self.time),
                    dev: self.dev,
                };
                self.screen.pics(&self.screen_settings, frame)
            }
        };
        self.screen.count_frame();
        Hud {
            bar,
            overlay,
            center,
            bar_layout,
            console: Vec::new(),
            menu: Vec::new(),
            crosshair,
            view_size,
            screen: pics,
            net_graph,
        }
    }

    /// `SCR_BeginLoadingPlaque` (VIEW-7.7): with the client connected and signed on, the
    /// centre print's time is up and the next screen is the loading plaque's; whether it is.
    /// The host stops the sounds, clears the notify lines, puts the console away and holds
    /// that screen until the new level's signon ends. Quake's `Host_Reconnect_f` asks for it
    /// as the server changes level; QuakeWorld's client, whose connection has no such
    /// signon, never does.
    pub fn begin_loading_plaque(&mut self) -> bool {
        if self.signon != CLIENT_SIGNONS {
            return false;
        }
        self.center.time_up();
        self.plaque = Plaque::Shown;
        true
    }

    /// The 2D layout the host draws the screen in, its look's (REND-13.10).
    pub const fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
    }

    /// The `screen.c` and `console.c` settings as the host reads them each frame (VIEW-7.1).
    pub const fn set_screen_settings(&mut self, settings: ScreenSettings) {
        self.screen_settings = settings;
    }

    /// The `screen.c` and `console.c` settings the client last read (VIEW-7.1).
    #[must_use]
    pub const fn screen_settings(&self) -> ScreenSettings {
        self.screen_settings
    }

    /// `cl.viewangles`.
    #[must_use]
    pub const fn viewangles(&self) -> [f32; 3] {
        self.viewangles
    }

    /// Sets `cl.viewangles`, as the host's input does.
    pub const fn set_viewangles(&mut self, angles: [f32; 3]) {
        self.viewangles = angles;
    }

    /// `V_cshift_f` (VIEW-4.9), the `v_cshift` command of `words`: "`cshift_empty.destcolor[0]
    /// = atoi(Cmd_Argv(1));`" and the next two, then "`cshift_empty.percent =
    /// atoi(Cmd_Argv(4));`", a word not given `""`, so 0.
    pub fn color_shift(&mut self, words: &[Vec<u8>]) {
        let arg = |n: usize| words.get(n).map_or(0, |word| qs_sim::atoi(word));
        self.view
            .set_empty_shift(SHIFT_COLOR_WORDS.map(arg), arg(SHIFT_PERCENT_WORD));
    }

    /// `V_BonusFlash_f` (VIEW-4.2), the `bf` command.
    pub fn bonus_flash(&mut self) {
        self.view.bonus_flash();
    }

    /// `V_StartPitchDrift` (VIEW-2.1), the `centerview` command.
    pub fn start_pitch_drift(&mut self) {
        self.view.start_pitch_drift(self.time, &self.view_settings);
    }

    /// `V_StopPitchDrift` (VIEW-2.1): the player looked for themselves.
    pub fn stop_pitch_drift(&mut self) {
        self.view.stop_pitch_drift(self.time);
    }

    /// `cl.time`.
    #[must_use]
    pub const fn time(&self) -> f32 {
        self.time
    }

    /// `cl.mtime[0]`, the time of the latest server message.
    #[must_use]
    pub const fn message_time(&self) -> f32 {
        self.mtime[0]
    }

    /// `cls.signon`, 0 to `CLIENT_SIGNONS` (CLIENT-1.5).
    #[must_use]
    pub const fn signon(&self) -> i32 {
        self.signon
    }

    /// The model of its server's list a QuakeWorld client could not load, which disconnected
    /// it (QW-14.2), until it next connects; `None` for a client of another game, which stops
    /// on such a model as it reads the level ([`ParseError::ModelNotFound`]).
    #[must_use]
    pub fn missing_model(&self) -> Option<&str> {
        match &self.state {
            GameState::QuakeWorld(qw) => qw.missing_model(),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
    }

    /// Whether it has signed on to its server's level: every signon stage read
    /// (`cls.signon == SIGNONS`, CLIENT-1.5), or for a QuakeWorld client, which counts no
    /// stages, `cls.state == ca_active` (QW-14.2).
    #[must_use]
    pub fn signed_on(&self) -> bool {
        match &self.state {
            GameState::QuakeWorld(qw) => qw.stage() == quakeworld::Stage::Active,
            GameState::Quake | GameState::Hexen2(_) => self.signon == CLIENT_SIGNONS,
        }
    }

    /// The `svc_damage` messages it has read, wrapping: the view's count, which a new level
    /// keeps (AGPLAY-3.3).
    #[must_use]
    pub const fn damage_read(&self) -> u32 {
        self.view.damage_read()
    }

    /// The `svc_damage` messages read since the count [`Self::damage_read`] was `since`, of the
    /// last [`crate::HITS_KEPT`] (AGPLAY-2.14).
    #[must_use]
    pub fn hits_since(&self, since: u32) -> Vec<crate::Damage> {
        self.view.hits_since(since)
    }

    /// The lines printed to the console or centred on the screen after the first `since` the
    /// client has read, of the last [`HEARD_KEPT`], and how many it has read in all
    /// (AGPLAY-2.12).
    #[must_use]
    pub fn heard_since(&self, since: u64) -> (Vec<&HeardLine>, u64) {
        self.heard.since(since)
    }

    /// The sounds the player heard start after the first `since`, of the last
    /// [`SOUNDS_KEPT`], oldest first, and how many it has heard in all (AGPLAY-2.16).
    #[must_use]
    pub fn sounds_since(&self, since: u64) -> (Vec<&HeardSound>, u64) {
        self.sounds.heard.since(since)
    }

    /// How many sounds the player had heard when the level began (AGPLAY-4.20): those after it
    /// are the level's.
    #[must_use]
    pub const fn sounds_before_level(&self) -> u64 {
        self.sounds.before_level
    }

    /// `cl.stats`.
    #[must_use]
    pub const fn stats(&self) -> &[i32; CLIENT_MAX_STATS] {
        &self.stats
    }

    /// `cl.items`.
    #[must_use]
    pub const fn items(&self) -> i32 {
        self.items
    }

    /// `cl.item_gettime`: when each item bit was last set (CLIENT-3.2).
    #[must_use]
    pub const fn item_gettime(&self) -> &[f32; 32] {
        &self.item_gettime
    }

    /// `cl.maxclients`.
    #[must_use]
    pub const fn maxclients(&self) -> usize {
        self.maxclients
    }

    /// `cl.gametype`.
    #[must_use]
    pub const fn gametype(&self) -> i32 {
        self.gametype
    }

    /// The level name (CLIENT-1.1).
    #[must_use]
    pub fn levelname(&self) -> &[u8] {
        &self.levelname
    }

    /// The scoreboard.
    #[must_use]
    pub fn scores(&self) -> &[Score] {
        &self.scores
    }

    /// The frags list the player's screen shows (AGPLAY-2.18): each player with a name, most
    /// frags first, ties in slot order (HUD-1.5, QW-16.5), a QuakeWorld spectator not among
    /// them; empty in a game of one, where no frags are drawn.
    #[must_use]
    pub fn standings(&self) -> Vec<Standing> {
        let (own, scores) = match &self.state {
            GameState::QuakeWorld(qw) => (Some(qw.playernum().index()), qw.playing(&self.scores)),
            GameState::Quake | GameState::Hexen2(_) if self.maxclients > 1 => {
                (self.viewentity.checked_sub(1), self.scores.clone())
            }
            GameState::Quake | GameState::Hexen2(_) => (None, Vec::new()),
        };
        crate::sort_frags(&scores)
            .into_iter()
            .filter_map(|slot| {
                let score = scores.get(slot)?;
                Some(Standing {
                    name: score.name.clone(),
                    frags: score.frags,
                    whose: if own == Some(slot) {
                        Whose::Own
                    } else {
                        Whose::Another
                    },
                })
            })
            .collect()
    }

    /// `cl.viewentity`.
    #[must_use]
    pub const fn viewentity(&self) -> usize {
        self.viewentity
    }

    /// `cl.intermission`: 0, or 1 to 3 (CLIENT-1.4).
    #[must_use]
    pub const fn intermission(&self) -> i32 {
        self.intermission
    }

    /// Which intermission shows, `None` while the level plays (AGPLAY-2.3).
    #[must_use]
    pub fn intermission_kind(&self) -> Option<IntermissionKind> {
        match (&self.state, self.intermission) {
            (_, 0) => None,
            (GameState::Hexen2(_), number) if hexen2::FINALES.contains(&number) => {
                Some(IntermissionKind::Finale)
            }
            (GameState::Hexen2(_), _) | (_, INTERMISSION_LEVEL_END) => {
                Some(IntermissionKind::LevelEnd)
            }
            (GameState::Quake | GameState::QuakeWorld(_), _) => Some(IntermissionKind::Finale),
        }
    }

    /// `cl.completed_time`.
    #[must_use]
    pub const fn completed_time(&self) -> f32 {
        self.completed_time
    }

    /// The host's clock, `realtime`, for this frame.
    pub const fn set_realtime(&mut self, realtime: f64) {
        self.realtime = realtime;
    }

    /// Hexen II's `M_NewMissionPackGame`'s `CL_SetupIntermission (12)` (H2-27.6): the
    /// screen before the mission pack's first map, with no server, its time counted from
    /// "`cl.completed_time = realtime;`". `false` for another game's client.
    pub fn start_menu_intermission(&mut self) -> bool {
        let Some(hexen2) = (match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }) else {
            return false;
        };
        let Ok(number) = hexen2.setup_intermission(hexen2::MENU_INTERMISSION) else {
            return false;
        };
        self.intermission = number;
        self.completed_time = double_to_float(self.realtime);
        true
    }

    /// Whether `key` going down ends the menu's intermission 12 with `map keep1` (H2-27.6):
    /// "`if (cl.intermission == 12 && down)`", reached by any key but Escape, which
    /// `Key_Event` sends to the menu and returns.
    #[must_use]
    pub fn key_starts_mission(&self, key: u8) -> bool {
        key != K_ESCAPE
            && match &self.state {
                GameState::Hexen2(_) => true,
                GameState::Quake | GameState::QuakeWorld(_) => false,
            }
            && self.intermission == hexen2::MENU_INTERMISSION
    }

    /// Whether the intermission hides the console and the menus,
    /// "`if (!(cl.intermission_flags & INTERMISSION_NO_MENUS))`" (H2-27.6).
    #[must_use]
    pub fn menus_hidden(&self) -> bool {
        self.intermission != 0
            && match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .and_then(Hexen2::intermission)
            .is_some_and(|screen| screen.flags & hexen2::NO_MENUS != 0)
    }

    /// `cl.cdtrack`, the track `svc_cdtrack` named (RRE-3).
    #[must_use]
    pub const fn cdtrack(&self) -> i32 {
        self.cdtrack.0
    }

    /// `cl.paused`.
    #[must_use]
    pub const fn paused(&self) -> bool {
        self.paused
    }

    /// `cl.onground`.
    #[must_use]
    pub const fn onground(&self) -> Footing {
        self.onground
    }

    /// `cl.inwater`.
    #[must_use]
    pub const fn inwater(&self) -> bool {
        self.inwater
    }

    /// `cl.idealpitch`.
    #[must_use]
    pub const fn idealpitch(&self) -> f32 {
        self.idealpitch
    }

    /// The entity slots, `cl_entities` up to `num_entities`.
    #[must_use]
    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }

    /// The static entities (CLIENT-1.3).
    #[must_use]
    pub fn statics(&self) -> &[Entity] {
        &self.statics
    }

    /// The models the server named, by precache index; `None` for index 0 and past the list.
    #[must_use]
    pub fn model(&self, index: ModelIndex) -> Option<&ModelInfo> {
        self.models.get(index.0).and_then(Option::as_ref)
    }

    /// The name of precached model `index`, such as `progs/soldier.mdl` (CLIENT-1.5).
    #[must_use]
    pub fn model_name(&self, index: ModelIndex) -> Option<&str> {
        self.model_names.get(index.0).map(String::as_str)
    }

    /// Every precached model's name, index 0 empty (CLIENT-1.5).
    #[must_use]
    pub fn model_names(&self) -> &[String] {
        &self.model_names
    }

    /// The light styles' strings (CLIENT-1.4).
    #[must_use]
    pub fn lightstyles(&self) -> &[Vec<u8>] {
        &self.lightstyles
    }

    /// The view state (VIEW).
    #[must_use]
    pub const fn view(&self) -> &ViewState {
        &self.view
    }

    /// The particles (PART).
    #[must_use]
    pub const fn particles(&self) -> &Particles {
        &self.particles
    }

    /// `CL_EntityNum (n)` (CLIENT-1.2).
    fn entity_num(&mut self, num: i32) -> Result<usize, ParseError> {
        let n = usize::try_from(num)
            .ok()
            .filter(|&n| n < self.limits.edicts)
            .ok_or(ParseError::EntityNumber(num))?;
        while self.entities.len() <= n {
            self.entities.push(Entity::new());
        }
        Ok(n)
    }

    // ---- the frame (CLIENT-5.1) ----

    /// `CL_ReadFromServer` and the frame's work after it: the clock advances by `frametime`,
    /// each of `packets` is read (CLIENT-1.4), the entities are relinked (CLIENT-5), the
    /// temporary entities built (CLIENT-6.4), the lights decayed (CLIENT-5.7), the
    /// particles moved (PART-3.1) and the view built (VIEW-3, VIEW-4). The events the
    /// messages raised are returned for the host.
    ///
    /// # Errors
    ///
    /// [`ParseError`] when a message cannot be read; the client's state is then as far as
    /// the message got, as id's `Host_Error` leaves it.
    pub fn frame(
        &mut self,
        frametime: f32,
        packets: &[Vec<u8>],
        models: &mut dyn Models,
        rand: &mut dyn Random,
    ) -> Result<Vec<Event>, ParseError> {
        if match &self.state {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        } {
            return self.frame_quakeworld(frametime, packets, models, rand);
        }
        self.screen_error()?;
        self.advance(frametime);
        let mut events = Vec::new();
        for packet in packets {
            // VIEW-7.4: "`cl.last_received_message = realtime;`" for each message read.
            self.screen.received();
            self.read_message(packet, models, rand, &mut events)?;
        }
        self.finish_frame(rand, &mut events)?;
        Ok(events)
    }

    /// H2-24.5: a `Host_Error` the last screen raised, which stops the next frame, recorded or
    /// not.
    fn screen_error(&mut self) -> Result<(), ParseError> {
        match match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }
        .and_then(Hexen2::take_screen_error)
        {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The start of a frame: the clock advances by `frametime`.
    fn advance(&mut self, frametime: f32) {
        self.oldtime = self.time;
        self.time += frametime;
        self.host_frametime = frametime;
        self.screen.advance(frametime);
    }

    /// The frame's work once its messages are read: the relink, the temporary entities, the
    /// lights, the particles, Hexen II's client effects, the palette and the centre print,
    /// for the `events` they raised.
    ///
    /// # Errors
    ///
    /// What Hexen II's client effects return.
    fn finish_frame(
        &mut self,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.relink_entities(rand);
        let mut tempents = self.update_temp_entities(rand);
        // H2-21.7: `CL_UpdateTEnts`, Hexen II's streams.
        tempents = tempents.saturating_add(self.update_streams_hexen2(rand));
        if match &self.state {
            GameState::QuakeWorld(_) => false,
            GameState::Quake | GameState::Hexen2(_) => true,
        } {
            self.count_frame(tempents);
        }
        self.finish_quakeworld();
        self.decay_lights();
        let frametime = self.time - self.oldtime;
        if let Some(h2) = match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            // H2-19.6: `Mod_PointInLeaf (p->org, cl.worldmodel)->contents`; a point the walk
            // cannot place is not empty.
            let world = self.world.as_ref();
            let contents = |p: [f32; 3]| {
                world
                    .and_then(|w| w.point_contents(p).ok())
                    .unwrap_or(BSP_CONTENTS_SOLID)
            };
            h2.particles
                .update(rand, (self.time, frametime, self.gravity), &contents);
            // H2-21.4: `CL_UpdateEffects` after `R_UpdateParticles`.
            self.update_effects_hexen2(rand)?;
        } else {
            self.particles.update(self.time, frametime, self.gravity);
        }
        self.update_palette();
        for event in events.iter() {
            match event {
                Event::CenterPrint(text) => {
                    self.center
                        .set(text, self.time, self.screen_settings.centertime);
                    self.heard.read(Shown::Centre, text);
                }
                Event::Print(text) => self.heard.read(Shown::Console, text),
                Event::NewMap { sounds, .. } => self.sounds.names.clone_from(sounds),
                Event::Sound(start) => self.sounds.start(self.viewentity, start),
                _ => {}
            }
        }
        // `SCR_CheckDrawCenterString`: "`scr_centertime_off -= host_frametime;`" (HUD-3.2).
        self.center.advance(self.host_frametime);
        // VIEW-7.13: `Con_DWarning`, "`if (!developer.value) return;`".
        let warnings = core::mem::take(&mut self.dev_warnings);
        if self.screen_settings.developer != 0.0 {
            events.extend(warnings.into_iter().map(Event::Print));
        }
        Ok(())
    }

    /// `CL_ReadFromServer`'s devstats once the temporary entities are built (VIEW-7.10): the
    /// visible entities, the `tempents` temporary ones, the beams alive and the lights alive,
    /// in its order; then, once the signon has reached 2, the static entities' efrags, as
    /// `R_CheckEfrags` takes them (VIEW-7.12).
    fn count_frame(&mut self, tempents: usize) {
        let time = self.time;
        let beams = self
            .beams
            .iter()
            .filter(|b| b.model != 0 && b.endtime >= time)
            .count();
        let dlights = self
            .dlights
            .iter()
            .filter(|l| l.die >= time && l.radius != 0.0)
            .count();
        let limits = self.limits;
        for (stat, value, max) in [
            (DevStat::Visedicts, self.visedicts.len(), limits.visedicts),
            (DevStat::Tempents, tempents, limits.temp_entities),
            (DevStat::Beams, beams, limits.beams),
            (DevStat::Dlights, dlights, limits.dlights),
        ] {
            self.record(stat, count_of(value), count_of(max));
        }
        if self.signon >= EFRAG_SIGNON {
            let efrags = self.efrags();
            self.record(DevStat::Efrags, efrags, 0);
        }
    }

    /// Takes count `stat`, keeping the warning it gives (VIEW-7.10, VIEW-7.13).
    fn record(&mut self, stat: DevStat, value: i32, max: i32) {
        self.dev_warnings.extend(self.dev.record(stat, value, max));
    }

    /// The efrags the static entities take, found when not yet known (VIEW-7.12).
    fn efrags(&mut self) -> i32 {
        if let Some(efrags) = self.efrags {
            return efrags;
        }
        let Some(world) = self.world.as_ref() else {
            return 0;
        };
        let mut total: usize = 0;
        for ent in &self.statics {
            // `R_AddEfrags`: "`if (!ent->model) return;`".
            let Some(info) = self.models.get(ent.model).and_then(Option::as_ref) else {
                continue;
            };
            let (mins, maxs) = match info.kind {
                ModelKind::Brush => {
                    let Some(brush) = u16::try_from(ent.model)
                        .ok()
                        .and_then(|m| world.model(f32::from(m)))
                    else {
                        continue;
                    };
                    (brush.mins, brush.maxs)
                }
                ModelKind::Alias { .. } | ModelKind::Sprite { .. } => info.bounds,
            };
            // "`VectorMA (ent->origin, scalefactor, entmodel->mins, r_emins);`", the same
            // sums as `VectorAdd` when the scale is 1.
            let scale = ent.scale.decode();
            let corner = |bound: [f32; 3]| {
                let mut out = ent.origin;
                for (o, b) in out.iter_mut().zip(bound) {
                    *o += scale * b;
                }
                out
            };
            total = total.saturating_add(world.efrags(corner(mins), corner(maxs)));
        }
        let efrags = count_of(total);
        self.efrags = Some(efrags);
        efrags
    }

    /// The server's counts of its last frame (VIEW-7.11): its edicts in use, which
    /// QuakeSpasm takes "`if (cls.signon == SIGNONS)`", then each datagram's size.
    pub fn record_server(&mut self, counts: &ServerCounts) {
        if let Some(edicts) = counts.edicts
            && self.signon == CLIENT_SIGNONS
        {
            self.record(DevStat::Edicts, edicts, counts.max_edicts);
        }
        for packet in &counts.packets {
            self.record(DevStat::Packet, packet.size, packet.max);
        }
    }

    /// QuakeSpasm's `dev_stats` and `dev_peakstats` (VIEW-7.10).
    #[must_use]
    pub const fn dev_stats(&self) -> DevStats {
        self.dev
    }

    /// How the centre print is shown: typed out through an intermission (HUD-3.3), else for
    /// its time (HUD-3.2).
    const fn center_mode(&self) -> CenterMode {
        if self.intermission == 0 {
            CenterMode::Timed
        } else {
            CenterMode::Intermission
        }
    }

    /// The scene after [`Client::frame`]: what the renderer draws.
    #[must_use]
    pub fn scene(&mut self) -> Scene {
        let mut refdef = self.render_view();
        // `S_Update (r_origin, vpn, vright, vup)`: what the next frame's sounds are heard by.
        self.sounds.listener = Listener::looking(refdef.origin, refdef.angles);
        // H2-17.8: `R_DrawViewModel` lights the view model before it decides not to draw it.
        self.view_model_origin =
            (refdef.weapon.model != ModelIndex::NONE).then_some(refdef.weapon.origin);
        // `R_DrawViewModel`: no weapon while invisible or dead (REND-4.11), nor for a
        // QuakeWorld spectator but from a player's eyes, `!Cam_DrawViewModel()` (QW-19.8).
        let watching = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .is_some_and(|qw| !qw.cam_draw_view_model());
        // H2-25.2: Hexen II's "`//rjr (cl.items & IT_INVISIBILITY) ||`" draws it while invisible.
        let unseen = match &self.state {
            GameState::Hexen2(_) => false,
            GameState::Quake | GameState::QuakeWorld(_) => true,
        } && self.items & IT_INVISIBILITY != 0;
        if watching || unseen || self.body() != Body::Alive {
            refdef.weapon.model = ModelIndex::NONE;
        }
        if let Some(h2) = match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            // H2-21.4: `r_origin`, which the next frame's snow reads.
            h2.set_view_origin(refdef.origin);
        }
        let weapon_poses = if refdef.weapon.model == ModelIndex::NONE {
            None
        } else {
            self.weapon.model = refdef.weapon.model.get();
            self.weapon.frame = refdef.weapon.frame;
            // CLIENT-9.8: the weapon takes the view entity's LERP_FINISH.
            self.weapon.lerpflags.finish = self
                .entities
                .get(self.viewentity)
                .and_then(|e| e.lerpflags.finish);
            self.alias_poses_for_weapon()
        };
        let h2 = match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        };
        let statics = self
            .statics
            .iter()
            .enumerate()
            .map(|(j, e)| SceneEntity {
                entity: EntitySlot::NONE,
                model: ModelIndex::new(e.model),
                origin: e.origin,
                angles: e.angles,
                frame: e.frame,
                colormap: 0,
                skin: e.skin,
                syncbase: 0.0,
                poses: None,
                alpha: e.alpha,
                scale: e.scale,
                looks: h2.and_then(|h| h.static_looks(j)).map(Looks::draw),
            })
            .collect();
        let blend = self.blend();
        Scene {
            time: self.time,
            maxclients: self.maxclients,
            entities: self.visedicts.clone(),
            statics,
            // VIEW-6.8: QuakeWorld's `V_RenderView` has no second view, nor Hexen II's
            // (H2-25.8).
            stereo: match self.state {
                GameState::Quake => self.view.stereo(&refdef, self.view_settings.lcd),
                GameState::QuakeWorld(_) | GameState::Hexen2(_) => None,
            },
            view: refdef,
            weapon_poses,
            weapon_alpha: self.weapon.alpha,
            weapon_looks: match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .map(|h2| {
                let (_, colorshade) = h2.view_looks();
                DrawLooks {
                    drawflags: i32::from(h2.weapon_drawflags(self.viewentity)),
                    colorshade,
                    ..DrawLooks::default()
                }
            }),
            blend,
            lights: self
                .dlights
                .iter()
                .filter(|l| l.die >= self.time && l.radius != 0.0)
                .map(|l| DynamicLight {
                    origin: l.origin,
                    radius: l.radius,
                    minlight: l.minlight,
                    color: l.color,
                    kind: l.kind,
                })
                .collect(),
            particles: match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .map_or_else(
                || {
                    self.particles
                        .active()
                        .iter()
                        .map(|p| SceneParticle {
                            origin: p.origin,
                            color: u8::try_from(p.color & PALETTE_MASK).unwrap_or(0),
                            ..SceneParticle::default()
                        })
                        .collect()
                },
                Hexen2::scene_particles,
            ),
            particle_texture: match self.state {
                GameState::Hexen2(_) => ParticleTexture::Hexen2,
                GameState::Quake | GameState::QuakeWorld(_) => ParticleTexture::Quake,
            },
            lightstyles: self.lightstyles.clone(),
            style_rates: match self.state {
                GameState::Hexen2(_) => StyleRates::Hexen2,
                GameState::Quake | GameState::QuakeWorld(_) => StyleRates::Quake,
            },
            colors: self.scores.iter().map(|score| score.colors).collect(),
            wearing: match &self.state {
                GameState::QuakeWorld(qw) => qw.wearing(),
                GameState::Hexen2(h2) => h2.wearing(),
                GameState::Quake => Wearing::Colors,
            },
        }
    }

    /// Whose view this is: Quake's, QuakeWorld's (VIEW-5) or Hexen II's (H2-25).
    const fn dialect(&self) -> Dialect {
        match self.state {
            GameState::QuakeWorld(_) => Dialect::QuakeWorld,
            GameState::Hexen2(_) => Dialect::Hexen2,
            GameState::Quake => Dialect::Quake,
        }
    }

    /// `R_SetupFrame`'s "`V_SetContentsColor (r_viewleaf->contents);`" and "`V_CalcBlend ();`"
    /// (VIEW-4.10): `contents`, the drawn map's leaf at `scene`'s eye, tints the view and
    /// `scene`'s blend is made again. A frame whose view is not rendered keeps the tint it had,
    /// as id's `V_RenderView` returns before `R_SetupFrame`.
    pub fn tint(&mut self, scene: &mut Scene, contents: Contents) {
        if !self.renders_view() {
            return;
        }
        let dialect = self.dialect();
        self.view
            .set_contents(contents, dialect, &self.view_settings);
        scene.blend = self.blend();
    }

    /// Whether a view is rendered this frame (VIEW-3.9): the view entity has arrived, and a
    /// QuakeWorld client is active, "`if (cls.state != ca_active) return;`".
    fn renders_view(&self) -> bool {
        self.entities.get(self.viewentity).is_some()
            && match &self.state {
                GameState::QuakeWorld(state) => Some(&**state),
                GameState::Quake | GameState::Hexen2(_) => None,
            }
            .is_none_or(|qw| qw.stage() == Stage::Active)
    }

    /// Whose view the frame is: QuakeWorld's from its simulated player, Hexen II's from
    /// `cl.v`, else Quake's.
    fn view_game(&self, quake_world: Option<SimulatedView>) -> ViewGame {
        match (
            quake_world,
            match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            },
        ) {
            (Some(sim), _) => ViewGame::QuakeWorld(sim.view),
            (None, Some(h2)) => ViewGame::Hexen2(Hexen2View {
                motion: Motion::of(h2.inventory("movetype").unwrap_or(0.0)),
            }),
            (None, None) => ViewGame::Quake,
        }
    }

    /// Whether the player is dead: Quake's "`cl.stats[STAT_HEALTH] <= 0`" (VIEW-3.2,
    /// REND-4.11), Hexen II's "`cl.v.health <= 0`", the float `svc_update_inv` sent (H2-25.1).
    fn body(&self) -> Body {
        let dead = match match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            Some(h2) => h2.inventory("health").unwrap_or(0.0) <= 0.0,
            None => self.stats[stat::HEALTH] <= 0,
        };
        if dead { Body::Dead } else { Body::Alive }
    }

    /// `V_RenderView` (VIEW-3.9): nothing before the map's entities arrive; while paused,
    /// Quake's and Hexen II's previous view stands, "`if (!cl.paused) V_CalcRefdef ();`", where
    /// QuakeWorld's has no such test. The drifts are `V_CalcRefdef`'s, so none runs in an
    /// intermission or while that view stands (VIEW-2.2, H2-25.4).
    fn render_view(&mut self) -> Refdef {
        let Some(entity) = self.entities.get(self.viewentity).copied() else {
            return Refdef::default();
        };
        let intermission = self.intermission != 0;
        if !intermission
            && self.paused
            && match &self.state {
                GameState::QuakeWorld(_) => false,
                GameState::Quake | GameState::Hexen2(_) => true,
            }
        {
            return self.held_view;
        }
        let refdef = self.calc_view(&entity);
        self.held_view = refdef;
        refdef
    }

    /// `V_CalcIntermissionRefdef`, or the drifts and `V_CalcRefdef`, for the view `entity`.
    fn calc_view(&mut self, entity: &Entity) -> Refdef {
        let intermission = self.intermission != 0;
        // CLIENT-10.7: "`if (noclip_anglehack || !cl.onground || cls.demoplayback )`": while a
        // demo plays the pitch drifts no more than in the air, and the drift is forgotten.
        // QW-26.5: QuakeWorld's "`if (view_message->onground == -1 || cls.demoplayback )`".
        let footing = if self.playback.is_some() || self.quakeworld_demo_playing() {
            Footing::InAir
        } else {
            self.onground
        };
        let quake_world = self.quakeworld_view();
        let game = self.view_game(quake_world);
        let drift = match quake_world {
            // VIEW-5.3: toward 0, by the last command sent's `forwardmove`.
            Some(SimulatedView { forwardmove, .. }) => Drift {
                time: self.time,
                frametime: self.host_frametime,
                footing,
                forwardmove,
                rules: DriftRules::QuakeWorld,
            },
            None => Drift {
                time: self.time,
                frametime: self.host_frametime,
                footing,
                forwardmove: self.forwardmove,
                rules: match (game, &self.state) {
                    // H2-25.3: held while flying or passing through walls, a move counted
                    // from the haste.
                    (ViewGame::Hexen2(view), GameState::Hexen2(h2)) => DriftRules::Hexen2 {
                        idealpitch: self.idealpitch,
                        motion: view.motion,
                        hasted: h2.inventory("hasted").unwrap_or(0.0),
                    },
                    (
                        ViewGame::Quake | ViewGame::QuakeWorld(_) | ViewGame::Hexen2(_),
                        GameState::Quake | GameState::QuakeWorld(_) | GameState::Hexen2(_),
                    ) => DriftRules::Quake {
                        idealpitch: self.idealpitch,
                    },
                },
            },
        };
        // H2-25.4: "`if (!cl.v.cameramode) { V_DriftPitch (); V_DriftRoll (); }`".
        let camera = match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }
        .map_or(Camera::Own, |h2| {
            Camera::of(h2.inventory("cameramode").unwrap_or(0.0))
        });
        if !intermission && camera == Camera::Own {
            self.view
                .drift_pitch(&drift, &mut self.viewangles, &self.view_settings);
        }
        // H2-25.4: `V_DriftRoll` returns "`if (cl.v.movetype == MOVETYPE_NOCLIP ||
        // cls.demoplayback)`".
        let hexen2_view = match game {
            ViewGame::Hexen2(view) => Some(view),
            ViewGame::Quake | ViewGame::QuakeWorld(_) => None,
        };
        if let (Some(view), Camera::Own, None) = (hexen2_view, camera, &self.playback)
            && !intermission
            && view.motion != Motion::Noclip
            && let Some(h2) = match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
        {
            self.view.drift_roll(
                self.host_frametime,
                h2.idealroll(),
                &mut self.viewangles,
                &self.view_settings,
            );
        }
        let input = ViewInput {
            time: self.time,
            frametime: self.host_frametime,
            steptime: self.time - self.oldtime,
            // VIEW-5.1: QuakeWorld's eye is `cl.simorg`, not the view entity, which a mod may
            // leave without a model and so never relinked.
            origin: quake_world.map_or(entity.origin, |sim| sim.origin),
            entity_angles: entity.angles,
            // VIEW-5.1: QuakeWorld's view turns by `cl.simangles`, which the prediction copied
            // from `cl.viewangles` before the drift.
            viewangles: quake_world.map_or(self.viewangles, |sim| sim.angles),
            velocity: quake_world.map_or(self.velocity, |sim| sim.velocity),
            viewheight: self.viewheight,
            punchangle: self.punchangle,
            onground: self.onground,
            body: self.body(),
            intermission,
            weapon: (
                usize::try_from(self.stats[stat::WEAPON]).unwrap_or(0),
                self.stats[stat::WEAPONFRAME],
            ),
            game,
        };
        let refdef = self.view.render(&input, &self.view_settings);
        if let Some(entity) = self.entities.get_mut(self.viewentity) {
            entity.angles = refdef.entity_angles;
        }
        refdef
    }

    /// `V_UpdatePalette`'s state each frame (VIEW-4.4, VIEW-4.5): Hexen II's powerup tint
    /// from `cl.v.artifact_active` (H2-25.10), its `cls.state == ca_active` always so for a
    /// client that is connected, as `ca_active` is `ca_connected` there.
    fn update_palette(&mut self) {
        match match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            Some(h2) => self
                .view
                .powerup_shift_hexen2(h2.inventory("artifact_active").unwrap_or(0.0)),
            None => self.view.powerup_shift(self.items),
        }
        self.view.fade(self.host_frametime);
    }

    /// `V_CalcBlend` (VIEW-4.6): Quake's by `gl_cshiftpercent`, or Hexen II's (H2-25.11).
    fn blend(&mut self) -> [f32; 4] {
        match self.state {
            GameState::Hexen2(_) => self.view.blend_hexen2(),
            GameState::Quake | GameState::QuakeWorld(_) => {
                self.view.blend(self.view_settings.cshiftpercent)
            }
        }
    }

    // ---- reading a message (CLIENT-1.4) ----

    /// `CL_ParseServerMessage`: one packet's commands, by Hexen II's reader for its client
    /// (H2-18.1), else by Quake's (CLIENT-1.4); a live frame, a recorded one and a demo's read
    /// alike.
    fn read_message(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        if match &self.state {
            GameState::Hexen2(_) => true,
            GameState::Quake | GameState::QuakeWorld(_) => false,
        } {
            self.read_message_hexen2(bytes, models, rand, events)
        } else {
            self.read_message_quake(bytes, models, rand, events)
        }
    }

    /// `CL_ParseServerMessage`: one packet's commands (CLIENT-1.4).
    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per server command, in protocol.h's order, reads best whole"
    )]
    fn read_message_quake(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.onground = Footing::InAir;
        let mut r = Reader::new(bytes).with_protocol(self.protocol);
        let mut stuffed = Vec::new();
        loop {
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if r.done() {
                self.run_stuffed_text(&stuffed, Dialect::Quake, events);
                return Ok(());
            }
            let cmd = r.byte();
            if cmd & U_SIGNAL != 0 {
                self.parse_update(&mut r, cmd & U_SIGNAL_BITS, rand)?;
                continue;
            }
            match cmd {
                SVC_NOP => {}
                SVC_TIME => {
                    self.mtime[1] = self.mtime[0];
                    self.mtime[0] = r.float();
                }
                SVC_CLIENTDATA => {
                    let mut bits = r.short() & SHORT_BITS;
                    // CLIENT-9.6: FitzQuake's third and fourth bytes of bits.
                    if bits & SU_EXTEND1 != 0 {
                        bits |= r.byte() << THIRD_SHIFT;
                    }
                    if bits & SU_EXTEND2 != 0 {
                        bits |= r.byte() << FOURTH_SHIFT;
                    }
                    self.parse_clientdata(&mut r, bits);
                }
                SVC_VERSION => {
                    let v = r.long();
                    let version = ProtocolVersion::from_number(v).ok_or(ParseError::Version(v))?;
                    self.protocol = self.protocol.with_version(version);
                    r.set_protocol(self.protocol);
                }
                SVC_DISCONNECT => {
                    self.run_stuffed_text(&stuffed, Dialect::Quake, events);
                    // `Host_EndGame`'s `CL_Disconnect`: "stop sounds (especially looping!)".
                    events.push(Event::StopAllSounds);
                    events.push(Event::Disconnect);
                    return Ok(());
                }
                SVC_PRINT => events.push(Event::Print(r.string())),
                SVC_CENTERPRINT => events.push(Event::CenterPrint(r.string())),
                // `Cbuf_AddText (MSG_ReadString ());`: the message's stuffed text runs as one
                // buffer once it is read, so a command stuffed in pieces runs whole (CLIENT-1.8).
                SVC_STUFFTEXT => stuffed.extend_from_slice(&r.string()),
                SVC_DAMAGE => {
                    let armor = r.byte();
                    let blood = r.byte();
                    let from = [r.coord(), r.coord(), r.coord()];
                    let entity = self
                        .entities
                        .get(self.viewentity)
                        .copied()
                        .unwrap_or_default();
                    let hit = Hit {
                        armor,
                        blood,
                        from,
                        origin: entity.origin,
                        angles: entity.angles,
                    };
                    let dialect = self.dialect();
                    self.view
                        .damage(self.time, &hit, dialect, &self.view_settings);
                }
                SVC_SERVERINFO => {
                    self.parse_serverinfo(&mut r, models, events)?;
                    r.set_protocol(self.protocol);
                }
                SVC_SETANGLE => {
                    self.viewangles = [r.angle(), r.angle(), r.angle()];
                }
                SVC_SETVIEW => {
                    self.viewentity = usize::try_from(r.short()).unwrap_or(0);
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
                    let sound = self.parse_sound(&mut r)?;
                    events.push(Event::Sound(sound));
                }
                SVC_STOPSOUND => {
                    let i = r.short();
                    events.push(Event::StopSound {
                        entity: SoundEntity::new(i >> SOUND_CHANNEL_SHIFT),
                        channel: i & SOUND_CHANNEL_MASK,
                    });
                }
                SVC_UPDATENAME => {
                    let i = r.byte();
                    let name = r.string();
                    self.score_mut(i)?.name = name;
                }
                SVC_UPDATEFRAGS => {
                    let i = r.byte();
                    let frags = r.short();
                    self.score_mut(i)?.frags = frags;
                }
                SVC_UPDATECOLORS => {
                    let i = r.byte();
                    let colors = r.byte();
                    self.score_mut(i)?.colors = colors;
                }
                SVC_PARTICLE => {
                    let org = [r.coord(), r.coord(), r.coord()];
                    let dir = [r.char(), r.char(), r.char()]
                        .map(|c| double_to_float(f64::from(c) * PARTICLE_DIRECTION_STEP));
                    let msgcount = r.byte();
                    let color = r.byte();
                    let count = if msgcount == PARTICLE_EXPLOSION_MARKER {
                        EXPLOSION_PARTICLES
                    } else {
                        msgcount
                    };
                    self.particles
                        .run_effect(rand, self.time, org, dir, color, count);
                }
                SVC_SPAWNBASELINE | SVC_SPAWNBASELINE2 => {
                    let i = r.short();
                    let n = self.entity_num(i)?;
                    let baseline = r.baseline(BaselineForm::of(cmd), self.limits.models)?;
                    if let Some(entity) = self.entities.get_mut(n) {
                        entity.baseline = baseline;
                    }
                }
                SVC_SPAWNSTATIC | SVC_SPAWNSTATIC2 => {
                    self.parse_static(&mut r, BaselineForm::of(cmd))?;
                }
                SVC_TEMP_ENTITY => self.parse_temp_entity(&mut r, rand, events)?,
                SVC_SETPAUSE => {
                    self.paused = r.byte() != 0;
                    events.push(Event::Pause(self.paused));
                }
                SVC_SIGNONNUM => {
                    let i = r.byte();
                    if i <= self.signon {
                        return Err(ParseError::Signon(i, self.signon));
                    }
                    self.signon = i;
                    events.push(Event::Signon(i));
                }
                SVC_KILLEDMONSTER => {
                    self.stats[stat::MONSTERS] = self.stats[stat::MONSTERS].wrapping_add(1);
                }
                SVC_FOUNDSECRET => {
                    self.stats[stat::SECRETS] = self.stats[stat::SECRETS].wrapping_add(1);
                }
                SVC_UPDATESTAT => {
                    let i = r.byte();
                    let value = r.long();
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.stats.get_mut(i))
                        .ok_or(ParseError::Stat(i))?;
                    *slot = value;
                }
                SVC_SPAWNSTATICSOUND | SVC_SPAWNSTATICSOUND2 => {
                    let origin = [r.coord(), r.coord(), r.coord()];
                    // CLIENT-9.7: `svc_spawnstaticsound2`'s sound is a short.
                    let sound = if cmd == SVC_SPAWNSTATICSOUND2 {
                        r.short() & SHORT_BITS
                    } else {
                        r.byte()
                    };
                    let sound = usize::try_from(sound).unwrap_or(0);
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
                    self.cdtrack = (r.byte(), r.byte());
                    events.push(Event::CdTrack {
                        track: self.cdtrack.0,
                        loop_track: self.cdtrack.1,
                    });
                }
                SVC_INTERMISSION => {
                    self.intermission = INTERMISSION_LEVEL_END;
                    self.completed_time = self.time;
                }
                SVC_FINALE | SVC_CUTSCENE => {
                    self.intermission = if cmd == SVC_FINALE {
                        INTERMISSION_FINALE
                    } else {
                        INTERMISSION_CUTSCENE
                    };
                    self.completed_time = self.time;
                    events.push(Event::CenterPrint(r.string()));
                }
                SVC_SELLSCREEN => events.push(Event::SellScreen),
                // RRE-2.3: "Ignoring svc_achievement (<id>)".
                SVC_ACHIEVEMENT => drop(r.string()),
                SVC_LOCALSOUND => {
                    let field_mask = r.byte();
                    let sound = if field_mask & SND_LARGESOUND != 0 {
                        r.short()
                    } else {
                        r.byte()
                    };
                    let sound = usize::try_from(sound)
                        .ok()
                        .filter(|&s| s < self.limits.sounds)
                        .ok_or(ParseError::LocalSound(sound))?;
                    events.push(Event::LocalSound(sound));
                }
                other => return Err(ParseError::Illegible(other)),
            }
        }
    }

    /// `Cbuf_AddText` of the text a message stuffed, run as `Cbuf_Execute` runs it (CLIENT-1.8):
    /// each line given to [`Self::run_stuffed_line`] with the `dialect` of the reader that read
    /// it.
    fn run_stuffed_text(&mut self, text: &[u8], dialect: Dialect, events: &mut Vec<Event>) {
        let mut rest = text;
        while !rest.is_empty() {
            let (line, next) = next_line(rest);
            rest = next;
            self.run_stuffed_line(line, &tokenize(line, ParseRules::Quake), dialect, events);
        }
    }

    /// One line of stuffed text, of `words`, that no QuakeWorld command of the client's runs
    /// (QW-14.2): `bf`, the client's `V_BonusFlash_f`, flashes the view (VIEW-4.2); any other
    /// command goes to the host as the local player's stuffed text, for its console (CLIENT-1.8,
    /// QW-15.10). Hexen II's `dialect` adds `df` and `wf`. A line with no word runs nothing.
    ///
    /// The dialect is the reader's, not [`Self::dialect`]: Hexen II's reader holds the
    /// client's Hexen II state apart while it reads.
    fn run_stuffed_line(
        &mut self,
        line: &[u8],
        words: &Words,
        dialect: Dialect,
        events: &mut Vec<Event>,
    ) {
        // H2-25.12: Hexen II's `V_Init` adds "`df`" and "`wf`".
        let hexen2_flashes = match dialect {
            Dialect::Hexen2 => true,
            Dialect::Quake | Dialect::QuakeWorld => false,
        };
        match words.argv.first().map(Vec::as_slice) {
            None => {}
            Some(b"bf") => self.view.bonus_flash(),
            Some(b"df") if hexen2_flashes => self.view.dark_flash(),
            Some(b"wf") if hexen2_flashes => self.view.white_flash(),
            Some(_) => {
                let mut line = line.to_vec();
                line.push(b'\n');
                events.push(Event::StuffText(line));
            }
        }
    }

    fn score_mut(&mut self, i: i32) -> Result<&mut Score, ParseError> {
        usize::try_from(i)
            .ok()
            .filter(|&i| i < self.maxclients)
            .and_then(|i| self.scores.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
    }

    /// `CL_ParseServerInfo` (CLIENT-1.1).
    fn parse_serverinfo(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.clear_state();
        let number = r.long();
        let version = ProtocolVersion::from_number(number).ok_or(ParseError::Version(number))?;
        // CLIENT-9.2: 999's flags follow; the others have none.
        let flags = if version.has_flags() {
            ProtocolFlags::from_bits(u32::from_le_bytes(r.long().to_le_bytes()))
        } else {
            ProtocolFlags::NONE
        };
        self.protocol = Protocol::new(version, flags);
        r.set_protocol(self.protocol);
        let maxclients = r.byte();
        self.maxclients = usize::try_from(maxclients)
            .ok()
            .filter(|&n| (1..=CLIENT_MAX_SCOREBOARD).contains(&n))
            .ok_or(ParseError::MaxClients(maxclients))?;
        self.scores = vec![Score::default(); self.maxclients];
        self.gametype = r.byte();
        self.levelname = r.string();
        self.print_level(events);
        let model_names = r
            .precache_names(self.limits.models)
            .ok_or(ParseError::TooManyPrecaches)?;
        let sound_names = r
            .precache_names(self.limits.sounds)
            .ok_or(ParseError::TooManyPrecaches)?;
        // CLIENT-8.3: entry 0 is counted.
        for warning in [
            PrecacheWarning::models(model_names.len().saturating_add(1), self.limits.models),
            PrecacheWarning::sounds(sound_names.len().saturating_add(1), self.limits.sounds),
        ]
        .into_iter()
        .flatten()
        {
            match warning {
                PrecacheWarning::Always(text) => events.push(Event::Print(text)),
                PrecacheWarning::Developer(text) => self.dev_warnings.push(text),
            }
        }
        self.load_precaches(models, model_names, sound_names, events)
    }

    /// CLIENT-1.7: "separate the printfs so the server message can have a color": the divider,
    /// then the level's name after the colour byte 2.
    fn print_level(&self, events: &mut Vec<Event>) {
        let mut divider = b"\n\n\x1d".to_vec();
        divider.extend([DIVIDER_MIDDLE; DIVIDER_LENGTH]);
        divider.extend(b"\x1f\n\n");
        events.push(Event::Print(divider));
        let mut name = vec![CONSOLE_MARK];
        name.extend_from_slice(&self.levelname);
        name.push(b'\n');
        events.push(Event::Print(name));
    }

    /// The end of `CL_ParseServerInfo` (CLIENT-1.1): each of `model_names` loaded as model 1
    /// on, the sounds counted, the world made entity 0's model and the new map announced.
    fn load_precaches(
        &mut self,
        models: &mut dyn Models,
        model_names: Vec<String>,
        sound_names: Vec<String>,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.models = vec![None];
        self.model_names = vec![String::new()];
        self.model_names.extend(model_names.iter().cloned());
        for name in &model_names {
            let info = models
                .describe(name)
                .ok_or_else(|| ParseError::ModelNotFound(name.clone()))?;
            self.models.push(Some(info));
        }
        self.sound_count = sound_names.len().saturating_add(1);
        // The world is model 1; CL_EntityNum (0) holds it.
        self.entity_num(0)?;
        if let Some(world) = self.entities.first_mut() {
            world.model = 1;
        }
        events.push(Event::NewMap {
            level: self.levelname.clone(),
            models: model_names,
            sounds: sound_names,
        });
        Ok(())
    }

    /// `CL_ParseUpdate (bits)` (CLIENT-2), with the FitzQuake lineage's lerp flags
    /// (CLIENT-7.1) and FitzQuake's fields (CLIENT-9.3).
    #[expect(
        clippy::too_many_lines,
        reason = "CL_ParseUpdate reads its fields in the message's order, which reads best whole"
    )]
    fn parse_update(
        &mut self,
        r: &mut Reader<'_>,
        bits: i32,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        if self.signon == CLIENT_SIGNONS - 1 {
            self.signon = CLIENT_SIGNONS;
        }
        let mut bits = bits;
        if bits & U_MOREBITS != 0 {
            bits |= r.byte() << BYTE_BITS;
        }
        // CLIENT-9.3: FitzQuake's third and fourth bytes of bits.
        let fitz = !r.protocol().is_netquake();
        if fitz {
            if bits & U_EXTEND1 != 0 {
                bits |= r.byte() << THIRD_SHIFT;
            }
            if bits & U_EXTEND2 != 0 {
                bits |= r.byte() << FOURTH_SHIFT;
            }
        }
        let num = if bits & U_LONGENTITY != 0 {
            r.short()
        } else {
            r.byte()
        };
        let n = self.entity_num(num)?;
        let maxclients = self.maxclients;
        let mtime = self.mtime;
        let Some(ent) = self.entities.get_mut(n) else {
            return Err(ParseError::EntityNumber(num));
        };
        #[expect(
            clippy::float_cmp,
            reason = "spec CLIENT-2.2: a slot whose msgtime is not exactly the previous message's time is forced"
        )]
        let mut forcelink = ent.msgtime != mtime[1];
        if ent.msgtime + CLIENT_LERP_RESET_GAP < mtime[0] {
            ent.lerpflags.reset_anim = true;
        }
        ent.msgtime = mtime[0];
        let mut modnum = if bits & U_MODEL != 0 {
            let modnum = r.byte();
            usize::try_from(modnum)
                .ok()
                .filter(|&m| m < self.limits.models)
                .ok_or(ParseError::BadModel(modnum))?
        } else {
            ent.baseline.modelindex
        };
        ent.frame = if bits & U_FRAME != 0 {
            r.byte()
        } else {
            ent.baseline.frame
        };
        let colormap = if bits & U_COLORMAP != 0 {
            r.byte()
        } else {
            ent.baseline.colormap
        };
        if colormap != 0 && usize::try_from(colormap).unwrap_or(usize::MAX) > maxclients {
            return Err(ParseError::BadColormap(colormap));
        }
        ent.colormap = colormap;
        ent.skin = if bits & U_SKIN != 0 {
            r.byte()
        } else {
            ent.baseline.skin
        };
        ent.effects = if bits & U_EFFECTS != 0 {
            r.byte()
        } else {
            ent.baseline.effects
        };
        ent.msg_origins[1] = ent.msg_origins[0];
        ent.msg_angles[1] = ent.msg_angles[0];
        let mut origin = ent.baseline.origin;
        let mut angles = ent.baseline.angles;
        for (i, (origin_bit, angle_bit)) in [
            (U_ORIGIN1, U_ANGLE1),
            (U_ORIGIN2, U_ANGLE2),
            (U_ORIGIN3, U_ANGLE3),
        ]
        .into_iter()
        .enumerate()
        {
            if bits & origin_bit != 0
                && let Some(o) = origin.get_mut(i)
            {
                *o = r.coord();
            }
            if bits & angle_bit != 0
                && let Some(a) = angles.get_mut(i)
            {
                *a = r.angle();
            }
        }
        ent.msg_origins[0] = origin;
        ent.msg_angles[0] = angles;
        // CLIENT-7.1: U_STEP, id's U_NOLERP, marks a stepping entity and forces it.
        if bits & U_STEP != 0 {
            ent.lerpflags.movestep = true;
            ent.forcelink = true;
        } else {
            ent.lerpflags.movestep = false;
        }
        if fitz {
            // CLIENT-9.3: the alpha, the scale and the high bytes, then LERP_FINISH (CLIENT-9.5).
            ent.alpha = if bits & U_ALPHA != 0 {
                EntAlpha::from_byte(r.byte_u8())
            } else {
                ent.baseline.alpha
            };
            ent.scale = if bits & U_SCALE != 0 {
                EntScale::from_byte(r.byte_u8())
            } else {
                ent.baseline.scale
            };
            if bits & U_FRAME2 != 0 {
                ent.frame = (ent.frame & LOW_BYTE) | (r.byte() << HIGH_SHIFT);
            }
            if bits & U_MODEL2 != 0 {
                let high = usize::try_from(r.byte()).unwrap_or(0) << HIGH_SHIFT;
                modnum = (modnum & usize::from(u8::MAX)) | high;
            }
            ent.lerpflags.finish = (bits & U_LERPFINISH != 0)
                .then(|| ent.msgtime + double_to_float(f64::from(r.byte()) / f64::from(u8::MAX)));
        } else {
            // CLIENT-9.3: "if this bit is set, assume this is PROTOCOL_NEHAHRA".
            ent.alpha = if bits & U_TRANS != 0 {
                let a = r.float();
                let b = r.float();
                #[expect(
                    clippy::float_cmp_const,
                    reason = "spec CLIENT-9.3: Nehahra's third float follows when the first is exactly 2"
                )]
                if a == NEHAHRA_FULLBRIGHT {
                    r.float();
                }
                EntAlpha::encode(b)
            } else {
                ent.baseline.alpha
            };
            ent.scale = ent.baseline.scale;
        }
        let model = self.models.get(modnum).and_then(Option::as_ref);
        if modnum != ent.model {
            ent.model = modnum;
            ent.lerpflags.reset_anim = true;
            match model {
                Some(info) => {
                    ent.syncbase = if info.random_sync {
                        double_to_float(f64::from(rand.rand() & SYNC_RANGE) / f64::from(SYNC_RANGE))
                    } else {
                        0.0
                    };
                }
                None => forcelink = true,
            }
        }
        if forcelink {
            ent.msg_origins[1] = ent.msg_origins[0];
            ent.origin = ent.msg_origins[0];
            ent.msg_angles[1] = ent.msg_angles[0];
            ent.angles = ent.msg_angles[0];
            ent.forcelink = true;
        }
        Ok(())
    }

    /// `CL_ParseClientdata (bits)` (CLIENT-3).
    fn parse_clientdata(&mut self, r: &mut Reader<'_>, bits: i32) {
        self.viewheight = if bits & SU_VIEWHEIGHT != 0 {
            int_to_float(r.char())
        } else {
            CLIENT_DEFAULT_VIEWHEIGHT
        };
        self.idealpitch = if bits & SU_IDEALPITCH != 0 {
            int_to_float(r.char())
        } else {
            0.0
        };
        self.mvelocity[1] = self.mvelocity[0];
        for i in 0..AXES {
            let punch = if bits & (SU_PUNCH1 << i) != 0 {
                int_to_float(r.char())
            } else {
                0.0
            };
            let velocity = if bits & (SU_VELOCITY1 << i) != 0 {
                int_to_float(r.char().wrapping_mul(VELOCITY_STEP))
            } else {
                0.0
            };
            if let Some(p) = self.punchangle.get_mut(i) {
                *p = punch;
            }
            if let Some(v) = self.mvelocity[0].get_mut(i) {
                *v = velocity;
            }
        }
        let items = r.long();
        if self.items != items {
            for (j, gettime) in self.item_gettime.iter_mut().enumerate() {
                let bit = 1_i32.wrapping_shl(u32::try_from(j).unwrap_or(0));
                if items & bit != 0 && self.items & bit == 0 {
                    *gettime = self.time;
                }
            }
            self.items = items;
        }
        self.onground = if bits & SU_ONGROUND != 0 {
            Footing::OnGround
        } else {
            Footing::InAir
        };
        self.inwater = bits & SU_INWATER != 0;
        self.stats[stat::WEAPONFRAME] = if bits & SU_WEAPONFRAME != 0 {
            r.byte()
        } else {
            0
        };
        self.stats[stat::ARMOR] = if bits & SU_ARMOR != 0 { r.byte() } else { 0 };
        self.stats[stat::WEAPON] = if bits & SU_WEAPON != 0 { r.byte() } else { 0 };
        self.stats[stat::HEALTH] = r.short();
        self.stats[stat::AMMO] = r.byte();
        for i in 0..AMMO_STATS {
            let value = r.byte();
            if let Some(slot) = self.stats.get_mut(stat::SHELLS.saturating_add(i)) {
                *slot = value;
            }
        }
        let weapon = r.byte();
        self.stats[stat::ACTIVEWEAPON] = match self.game.server() {
            GameKind::Standard => weapon,
            GameKind::MissionPack => 1_i32.wrapping_shl(u32::try_from(weapon).unwrap_or(0)),
        };
        // CLIENT-9.6: FitzQuake's high bytes, then the weapon's alpha.
        for (bit, slot) in [
            (SU_WEAPON2, stat::WEAPON),
            (SU_ARMOR2, stat::ARMOR),
            (SU_AMMO2, stat::AMMO),
            (SU_SHELLS2, stat::SHELLS),
            (SU_NAILS2, stat::NAILS),
            (SU_ROCKETS2, stat::ROCKETS),
            (SU_CELLS2, stat::CELLS),
            (SU_WEAPONFRAME2, stat::WEAPONFRAME),
        ] {
            if bits & bit != 0 {
                let high = r.byte() << HIGH_SHIFT;
                if let Some(stat) = self.stats.get_mut(slot) {
                    *stat |= high;
                }
            }
        }
        self.weapon.alpha = if bits & SU_WEAPONALPHA != 0 {
            EntAlpha::from_byte(r.byte_u8())
        } else {
            EntAlpha::DEFAULT
        };
    }

    /// `CL_ParseStatic` (CLIENT-1.3), `svc_spawnstatic2`'s by its bits (CLIENT-9.4).
    fn parse_static(&mut self, r: &mut Reader<'_>, form: BaselineForm) -> Result<(), ParseError> {
        if self.statics.len() >= self.limits.statics {
            return Err(ParseError::TooManyStatics);
        }
        let baseline = r.baseline(form, self.limits.models)?;
        let mut ent = Entity::new();
        ent.baseline = baseline;
        ent.model = baseline.modelindex;
        ent.frame = baseline.frame;
        ent.colormap = 0;
        ent.skin = baseline.skin;
        ent.effects = baseline.effects;
        ent.origin = baseline.origin;
        ent.angles = baseline.angles;
        ent.alpha = baseline.alpha;
        ent.scale = baseline.scale;
        self.statics.push(ent);
        self.efrags = None;
        Ok(())
    }

    /// `CL_ParseStartSoundPacket` (CLIENT-4.1).
    fn parse_sound(&self, r: &mut Reader<'_>) -> Result<SoundStart, ParseError> {
        let field_mask = r.byte();
        let volume = if field_mask & SND_VOLUME != 0 {
            r.byte()
        } else {
            SND_PACKET_VOLUME
        };
        let attenuation = if field_mask & SND_ATTENUATION != 0 {
            double_to_float(f64::from(r.byte()) / SOUND_ATTENUATION_STEP)
        } else {
            SND_PACKET_ATTENUATION
        };
        // CLIENT-9.7: FitzQuake's large entity and large sound.
        let (ent, channel) = if field_mask & SND_LARGEENTITY != 0 {
            let ent = r.short() & SHORT_BITS;
            (ent, r.byte())
        } else {
            let channel = r.short() & SHORT_BITS;
            (channel >> SOUND_CHANNEL_SHIFT, channel & SOUND_CHANNEL_MASK)
        };
        let sound_num = if field_mask & SND_LARGESOUND != 0 {
            r.short() & SHORT_BITS
        } else {
            r.byte()
        };
        // "if (sound_num >= MAX_SOUNDS)", a signed comparison.
        if usize::try_from(sound_num).is_ok_and(|n| n >= self.limits.sounds) {
            return Err(ParseError::SoundNumber(sound_num));
        }
        if usize::try_from(ent).unwrap_or(usize::MAX) > self.limits.edicts {
            return Err(ParseError::SoundEntity(ent));
        }
        let origin = [r.coord(), r.coord(), r.coord()];
        Ok(SoundStart {
            entity: SoundEntity::new(ent),
            channel,
            sound: SoundRef::Index(usize::try_from(sound_num).unwrap_or(0)),
            origin,
            volume: double_to_float(f64::from(volume) / SOUND_VOLUME_FULL),
            attenuation,
        })
    }

    /// `CL_ParseTEnt` (CLIENT-6.1 to CLIENT-6.3).
    fn parse_temp_entity(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let kind = r.byte();
        self.temp_entity(kind, r, rand, events)
    }

    /// The temporary entity `kind`, its type byte read, as `CL_ParseTEnt` reads the rest.
    fn temp_entity(
        &mut self,
        kind: i32,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let time = self.time;
        match kind {
            TE_WIZSPIKE | TE_KNIGHTSPIKE | TE_SPIKE | TE_SUPERSPIKE | TE_GUNSHOT => {
                let pos = [r.coord(), r.coord(), r.coord()];
                let (color, count) = match kind {
                    TE_WIZSPIKE => WIZSPIKE_EFFECT,
                    TE_KNIGHTSPIKE => KNIGHTSPIKE_EFFECT,
                    TE_SPIKE => SPIKE_EFFECT,
                    _ => GUNSHOT_EFFECT,
                };
                self.particles
                    .run_effect(rand, time, pos, [0.0; AXES], color, count);
                match kind {
                    TE_WIZSPIKE => events.push(Self::temp_sound("wizard/hit.wav", pos)),
                    TE_KNIGHTSPIKE => events.push(Self::temp_sound("hknight/hit.wav", pos)),
                    TE_SPIKE | TE_SUPERSPIKE => events.push(Self::ricochet(rand, pos)),
                    _ => {}
                }
            }
            TE_EXPLOSION | TE_EXPLOSION2 => {
                let pos = [r.coord(), r.coord(), r.coord()];
                if kind == TE_EXPLOSION {
                    self.particles.explosion(rand, time, pos);
                } else {
                    let color_start = r.byte();
                    let color_length = r.byte();
                    self.particles
                        .explosion2(rand, time, pos, color_start, color_length);
                }
                self.explosion_light(pos);
                events.push(Self::temp_sound(EXPLOSION_SOUND, pos));
            }
            TE_TAREXPLOSION => {
                let pos = [r.coord(), r.coord(), r.coord()];
                self.particles.blob_explosion(rand, time, pos);
                events.push(Self::temp_sound(EXPLOSION_SOUND, pos));
            }
            TE_LIGHTNING1 | TE_LIGHTNING2 | TE_LIGHTNING3 | TE_BEAM => {
                let model = match kind {
                    TE_LIGHTNING1 => LIGHTNING1_MODEL,
                    TE_LIGHTNING2 => LIGHTNING2_MODEL,
                    TE_LIGHTNING3 => LIGHTNING3_MODEL,
                    _ => BEAM_MODEL,
                };
                self.parse_beam(r, model);
            }
            TE_LAVASPLASH => {
                let pos = [r.coord(), r.coord(), r.coord()];
                self.particles.lava_splash(rand, time, pos);
            }
            TE_TELEPORT => {
                let pos = [r.coord(), r.coord(), r.coord()];
                self.particles.teleport_splash(rand, time, pos);
            }
            other => return Err(ParseError::TempEntity(other)),
        }
        Ok(())
    }

    /// A temporary entity's sound at `pos`: entity -1, channel 0, full volume and
    /// attenuation 1 (CLIENT-6.1).
    fn temp_sound(name: &'static str, pos: [f32; 3]) -> Event {
        Event::Sound(SoundStart {
            entity: SoundEntity::TEMPORARY,
            channel: 0,
            sound: SoundRef::Name(name),
            origin: pos,
            volume: 1.0,
            attenuation: 1.0,
        })
    }

    /// A spike's hit (CLIENT-6.1, H2-18.12): `tink1` when `rand() % 5`, else `ric1`, `ric2`
    /// or `ric3` by `rand() & 3`.
    fn ricochet(rand: &mut dyn Random, pos: [f32; 3]) -> Event {
        if rand.rand().checked_rem(RICOCHET_ODDS).unwrap_or(0) != 0 {
            return Self::temp_sound("weapons/tink1.wav", pos);
        }
        let name = match rand.rand() & RICOCHET_MASK {
            1 => "weapons/ric1.wav",
            2 => "weapons/ric2.wav",
            _ => "weapons/ric3.wav",
        };
        Self::temp_sound(name, pos)
    }

    /// An explosion's light at `pos` (CLIENT-6.1, H2-18.12): radius 350, half a second,
    /// fading 300 a second.
    fn explosion_light(&mut self, pos: [f32; 3]) {
        let die = self.time + EXPLOSION_LIGHT_TIME;
        let dl = self.alloc_dlight(0);
        dl.origin = pos;
        dl.radius = EXPLOSION_LIGHT_RADIUS;
        dl.die = die;
        dl.decay = EXPLOSION_LIGHT_DECAY;
    }

    /// `CL_ParseBeam (m)` (CLIENT-6.2).
    fn parse_beam(&mut self, r: &mut Reader<'_>, model: usize) {
        let ent = r.short();
        let start = [r.coord(), r.coord(), r.coord()];
        let end = [r.coord(), r.coord(), r.coord()];
        let time = self.time;
        let set = |b: &mut Beam| {
            b.entity = ent;
            b.model = model;
            b.endtime = time + CLIENT_BEAM_TIME;
            b.start = start;
            b.end = end;
        };
        if let Some(b) = self.beams.iter_mut().find(|b| b.entity == ent) {
            set(b);
            return;
        }
        if let Some(b) = self
            .beams
            .iter_mut()
            .find(|b| b.model == 0 || b.endtime < time)
        {
            set(b);
        }
        // Else: `beam list overflow!`, a console message.
    }

    // ---- lights (CLIENT-5.7) ----

    /// `CL_AllocDlight (key)`.
    fn alloc_dlight(&mut self, key: i32) -> &mut DLight {
        let time = self.time;
        let index = if key != 0 {
            self.dlights.iter().position(|dl| dl.key == key)
        } else {
            None
        };
        let index = index
            .or_else(|| self.dlights.iter().position(|dl| dl.die < time))
            .unwrap_or(0)
            .min(self.dlights.len().saturating_sub(1));
        // The index is within the array; the fallback never runs.
        let fallback = &mut self.spare_light;
        let dl = self.dlights.get_mut(index).unwrap_or(fallback);
        *dl = DLight {
            key,
            color: WHITE_LIGHT,
            ..DLight::default()
        };
        dl
    }

    /// `CL_DecayLights`.
    fn decay_lights(&mut self) {
        let time = self.time - self.oldtime;
        for dl in &mut self.dlights {
            if dl.die < self.time || dl.radius == 0.0 {
                continue;
            }
            dl.radius = (dl.radius - time * dl.decay).max(0.0);
        }
    }

    // ---- relinking (CLIENT-5) ----

    /// `CL_LerpPoint` (CLIENT-5.2): the client interpolates even with a local server, a
    /// deliberate divergence.
    fn lerp_point(&mut self) -> f32 {
        // QW-14.16: QuakeWorld's client draws each entity where its latest packet put it, "no
        // interpolation right now", and its clock (QW-14.14) is the host's, `cl.time = realtime - cls.latency -
        // cl_pushlatency.value*0.001; if (cl.time > realtime) cl.time = realtime;` with
        // `pushlatency` -999, never held to the messages' times.
        if match &self.state {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        } {
            return 1.0;
        }
        let mut f = self.mtime[0] - self.mtime[1];
        // CLIENT-10.7: "`if (!f || cls.timedemo || sv.active)`", but for the local server.
        let timedemo = self
            .playback
            .is_some_and(|playback| playback.pace == DemoPace::EveryFrame);
        if f == 0.0 || timedemo {
            self.time = self.mtime[0];
            return 1.0;
        }
        if f > CLIENT_LERP_MAX_GAP {
            self.mtime[1] = self.mtime[0] - CLIENT_LERP_MAX_GAP;
            f = CLIENT_LERP_MAX_GAP;
        }
        let mut frac = (self.time - self.mtime[1]) / f;
        if frac < 0.0 {
            if frac < LERP_BEHIND {
                self.time = self.mtime[1];
            }
            frac = 0.0;
        } else if frac > 1.0 {
            if frac > LERP_AHEAD {
                self.time = self.mtime[0];
            }
            frac = 1.0;
        }
        frac
    }

    /// `CL_RelinkEntities` (CLIENT-5.3 to CLIENT-5.6), with the move and animation lerps of
    /// CLIENT-7, and Hexen II's (H2-20).
    fn relink_entities(&mut self, rand: &mut dyn Random) {
        let frac = self.lerp_point();
        self.visedicts.clear();
        for (v, (m0, m1)) in self
            .velocity
            .iter_mut()
            .zip(self.mvelocity[0].iter().zip(self.mvelocity[1].iter()))
        {
            *v = m1 + frac * (m0 - m1);
        }
        // CLIENT-10.7: a playing demo's view turns between its last two messages' angles,
        // the short way round.
        if let Some(playback) = self.playback {
            let [latest, before] = playback.mviewangles;
            for (angle, (m0, m1)) in self.viewangles.iter_mut().zip(latest.iter().zip(before)) {
                let mut d = m0 - m1;
                if d > HALF_TURN {
                    d -= FULL_TURN;
                } else if d < -HALF_TURN {
                    d += FULL_TURN;
                }
                *angle = m1 + frac * d;
            }
        }
        let bobjrotate = anglemod(CLIENT_ROTATE_SPEED * self.time);
        let time = self.time;
        let viewentity = self.viewentity;
        let mtime0 = self.mtime[0];
        for i in 1..self.entities.len() {
            // H2-20.1: a Hexen II entity the frames have, `BE_ON`, stays when the latest
            // message leaves it out.
            let kept = match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .is_some_and(|h2| h2.kept(i));
            let Some(ent) = self.entities.get_mut(i) else {
                break;
            };
            if !ent.has_model() {
                continue;
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec CLIENT-5.4: a slot not in the latest message, by its exact time, loses its model"
            )]
            let missing = ent.msgtime != mtime0;
            if missing && !kept {
                ent.model = 0;
                ent.lerpflags.reset_move = true;
                ent.lerpflags.reset_anim = true;
                continue;
            }
            let oldorg = ent.origin;
            if ent.forcelink || missing {
                ent.origin = ent.msg_origins[0];
                ent.angles = ent.msg_angles[0];
            } else {
                let mut f = frac;
                let mut delta = [0.0_f32; AXES];
                for (d, (new, old)) in delta
                    .iter_mut()
                    .zip(ent.msg_origins[0].iter().zip(ent.msg_origins[1].iter()))
                {
                    *d = new - old;
                    if *d > CLIENT_TELEPORT_DISTANCE || *d < -CLIENT_TELEPORT_DISTANCE {
                        f = 1.0;
                    }
                }
                // CLIENT-7.2: a stepping entity under r_lerpmove is moved by its own lerp.
                if ent.lerpflags.movestep && self.lerp.moves {
                    f = 1.0;
                }
                #[expect(
                    clippy::float_cmp,
                    reason = "spec CLIENT-7.2: a teleport, f exactly 1 from a large delta, resets the move lerp"
                )]
                if f == 1.0 && delta.iter().any(|&d| d.abs() > CLIENT_TELEPORT_DISTANCE) {
                    ent.lerpflags.reset_move = true;
                }
                for j in 0..AXES {
                    let (Some(o), Some(d), Some(old)) = (
                        ent.origin.get_mut(j),
                        delta.get(j),
                        ent.msg_origins[1].get(j),
                    ) else {
                        break;
                    };
                    *o = old + f * d;
                    let (Some(a), Some(new), Some(old)) = (
                        ent.angles.get_mut(j),
                        ent.msg_angles[0].get(j),
                        ent.msg_angles[1].get(j),
                    ) else {
                        break;
                    };
                    let mut d = new - old;
                    if d > HALF_TURN {
                        d -= FULL_TURN;
                    } else if d < -HALF_TURN {
                        d += FULL_TURN;
                    }
                    *a = old + f * d;
                }
            }
            let model = self.models.get(ent.model).and_then(Option::as_ref);
            let model_flags = model.map_or(0, |m| m.flags);
            if model_flags & flags::ROTATE != 0 {
                ent.angles[1] = match self.state {
                    // H2-20.5: `R_RotateForEntity2`'s yaw, which starts from the origin.
                    GameState::Hexen2(_) => anglemod(
                        (ent.origin[0] + ent.origin[1]) * H2_ROTATE_PHASE + H2_ROTATE_SPEED * time,
                    ),
                    GameState::Quake | GameState::QuakeWorld(_) => bobjrotate,
                };
            }
            ent.forcelink = false;
            let effects = ent.effects;
            let moved = (oldorg, ent.origin);
            if match &self.state {
                GameState::Hexen2(_) => true,
                GameState::Quake | GameState::QuakeWorld(_) => false,
            } {
                self.relink_effects_hexen2(rand, i, moved, model_flags);
            } else {
                self.relink_effects(rand, i, moved, model_flags);
            }
            if i == viewentity {
                continue;
            }
            // H2-20.5: "`if (ent->effects & EF_NODRAW) continue;`".
            if match &self.state {
                GameState::Hexen2(_) => true,
                GameState::Quake | GameState::QuakeWorld(_) => false,
            } && effects & H2_EF_NODRAW != 0
            {
                continue;
            }
            if self.visedicts.len() < self.limits.visedicts {
                let scene = self.scene_entity(i);
                self.visedicts.push(scene);
            }
        }
    }

    /// `CL_RelinkEntities`' effects of slot `i`, which `moved` from its old origin to its
    /// new one, and its model's trail by `model_flags` (CLIENT-5.5 to CLIENT-5.8).
    fn relink_effects(
        &mut self,
        rand: &mut dyn Random,
        i: usize,
        (oldorg, origin): ([f32; 3], [f32; 3]),
        model_flags: i32,
    ) {
        let time = self.time;
        let Some(&Entity {
            angles, effects, ..
        }) = self.entities.get(i)
        else {
            return;
        };
        let n = i32::try_from(i).unwrap_or(0);
        if effects & EF_BRIGHTFIELD != 0 {
            self.particles.entity_field(rand, time, origin);
        }
        if effects & EF_MUZZLEFLASH != 0 {
            let (forward, _, _) = makevectors(angles);
            let radius = FLASH_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            let dl = self.alloc_dlight(n);
            dl.origin = [
                origin[0] + FLASH_AHEAD * forward[0],
                origin[1] + FLASH_AHEAD * forward[1],
                origin[2] + FLASH_UP + FLASH_AHEAD * forward[2],
            ];
            dl.radius = radius;
            dl.minlight = FLASH_MINLIGHT;
            dl.die = time + FLASH_TIME;
            if let Some(ent) = self.entities.get_mut(i) {
                ent.lerpflags.reset_anim = true;
                ent.lerpflags.reset_anim2 = true;
            }
            if i == self.viewentity {
                self.weapon.lerpflags.reset_anim = true;
                self.weapon.lerpflags.reset_anim2 = true;
            }
        }
        if effects & EF_BRIGHTLIGHT != 0 {
            let radius = BRIGHT_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            let dl = self.alloc_dlight(n);
            dl.origin = [origin[0], origin[1], origin[2] + BRIGHT_UP];
            dl.radius = radius;
            dl.die = time + ONE_FRAME;
        }
        // CLIENT-5.8: the rerelease's two coloured lights are dim lights.
        for (effect, color) in [
            (EF_DIMLIGHT, WHITE_LIGHT),
            (EF_QEX_QUADLIGHT, QUAD_COLOR),
            (EF_QEX_PENTALIGHT, PENTA_COLOR),
        ] {
            if effects & effect != 0 {
                let radius = DIM_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
                let dl = self.alloc_dlight(n);
                dl.origin = origin;
                dl.radius = radius;
                dl.die = time + ONE_FRAME;
                dl.color = color;
            }
        }
        // The first of the model's trail flags, in `CL_RelinkEntities`' order; a
        // QuakeWorld client left its trails in `CL_LinkPacketEntities` (QW-14.16).
        let trail = [
            (flags::GIB, Trail::Blood),
            (flags::ZOMGIB, Trail::SlightBlood),
            (flags::TRACER, Trail::Tracer),
            (flags::TRACER2, Trail::Tracer2),
            (flags::ROCKET, Trail::Rocket),
            (flags::GRENADE, Trail::Smoke),
            (flags::TRACER3, Trail::Voor),
        ]
        .into_iter()
        .filter(|_| match &self.state {
            GameState::QuakeWorld(_) => false,
            GameState::Quake | GameState::Hexen2(_) => true,
        })
        .find(|&(flag, _)| model_flags & flag != 0);
        if let Some((_, trail)) = trail {
            self.particles
                .rocket_trail(rand, time, (oldorg, origin), trail, TrailSpacing::Normal);
            if trail == Trail::Rocket {
                let dl = self.alloc_dlight(n);
                dl.origin = origin;
                dl.radius = ROCKET_LIGHT_RADIUS;
                dl.die = time + ROCKET_LIGHT_TIME;
            }
        }
    }

    /// Entity slot `i` as the renderer draws it, with its lerps set up (CLIENT-7.3,
    /// CLIENT-7.4).
    fn scene_entity(&mut self, i: usize) -> SceneEntity {
        let time = self.time;
        let lerp = self.lerp;
        let info = self
            .entities
            .get(i)
            .and_then(|e| self.models.get(e.model))
            .and_then(Option::as_ref)
            .cloned();
        let Some(ent) = self.entities.get_mut(i) else {
            return SceneEntity::default();
        };
        let (origin, angles) = ent.setup_transform(time, lerp);
        let poses = info
            .as_ref()
            .filter(|m| matches!(m.kind, ModelKind::Alias { .. }))
            .map(|m| ent.setup_alias_frame(m, time, lerp));
        SceneEntity {
            entity: EntitySlot::new(i),
            model: ModelIndex::new(ent.model),
            origin,
            angles,
            frame: ent.frame,
            colormap: ent.colormap,
            skin: ent.skin,
            syncbase: ent.syncbase,
            poses,
            alpha: ent.alpha,
            scale: ent.scale,
            looks: match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .and_then(|h| h.entity(i))
            .map(|h| h.looks.draw()),
        }
    }

    /// The weapon's poses (CLIENT-7.3), after `cl.viewent`'s model and frame are set.
    fn alias_poses_for_weapon(&mut self) -> Option<PoseBlend> {
        let info = self.models.get(self.weapon.model)?.as_ref()?.clone();
        matches!(info.kind, ModelKind::Alias { .. })
            .then(|| self.weapon.setup_alias_frame(&info, self.time, self.lerp))
    }

    /// `CL_UpdateTEnts` (CLIENT-6.4): a temporary entity every 30 units along each live
    /// beam, walked with its own index (a deliberate divergence from id's undefined read).
    fn update_temp_entities(&mut self, rand: &mut dyn Random) -> usize {
        let time = self.time;
        let mut count = 0;
        // QW-14.17: QuakeWorld's own beams start at `cl.simorg`.
        let viewentity_origin = match match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            Some(qw) => qw.simorg(),
            None => self
                .entities
                .get(self.viewentity)
                .map_or_default(|e| e.origin),
        };
        let viewentity = i32::try_from(self.viewentity).unwrap_or(-1);
        let beam_models: Vec<usize> = (1..=CLIENT_BEAM_MODELS.len())
            .map(|m| self.beam_model_index(m))
            .collect();
        for b in &mut self.beams {
            if b.model == 0 || b.endtime < time {
                continue;
            }
            if b.entity == viewentity {
                b.start = viewentity_origin;
            }
            let [sx, sy, sz] = b.start;
            let [ex, ey, ez] = b.end;
            let dist = [ex - sx, ey - sy, ez - sz];
            let (yaw, pitch) = if dist[1] == 0.0 && dist[0] == 0.0 {
                (0.0, if dist[2] > 0.0 { PITCH_UP } else { PITCH_DOWN })
            } else {
                let yaw = f64::from(dist[1]).atan2(f64::from(dist[0])) * f64::from(HALF_TURN)
                    / core::f64::consts::PI;
                let mut yaw = int_to_float(double_to_int(yaw));
                if yaw < 0.0 {
                    yaw += FULL_TURN;
                }
                let forward =
                    double_to_float(f64::from(dist[0] * dist[0] + dist[1] * dist[1]).sqrt());
                let pitch = f64::from(dist[2]).atan2(f64::from(forward)) * f64::from(HALF_TURN)
                    / core::f64::consts::PI;
                let mut pitch = int_to_float(double_to_int(pitch));
                if pitch < 0.0 {
                    pitch += FULL_TURN;
                }
                (yaw, pitch)
            };
            let mut org = b.start;
            let (unit, mut d) = vector_normalize(dist);
            let model = beam_models
                .get(b.model.wrapping_sub(1))
                .copied()
                .unwrap_or(0);
            while d > 0.0 {
                if self.visedicts.len() >= self.limits.visedicts
                    || count >= self.limits.temp_entities
                {
                    return count;
                }
                count = count.saturating_add(1);
                let roll = int_to_float(rand.rand().checked_rem(BEAM_ROLLS).unwrap_or(0));
                self.visedicts.push(SceneEntity {
                    entity: EntitySlot::NONE,
                    model: ModelIndex::new(model),
                    origin: org,
                    angles: [pitch, yaw, roll],
                    frame: 0,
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
                });
                for (o, u) in org.iter_mut().zip(unit) {
                    *o += u * CLIENT_BEAM_STEP;
                }
                d -= CLIENT_BEAM_STEP;
            }
        }
        count
    }

    /// The precache index a beam's model has, found by name among the server's models;
    /// the host precaches the four beam models with the map, so one is always there.
    fn beam_model_index(&self, beam: usize) -> usize {
        let name = CLIENT_BEAM_MODELS
            .get(beam.wrapping_sub(1))
            .copied()
            .unwrap_or_default();
        self.model_names.iter().position(|n| n == name).unwrap_or(0)
    }
}

/// `CLAMP (0.0f, elapsed / span, 1.0f)`, a span of 0 or less finished at 1 (CLIENT-9.5), where
/// QuakeSpasm's 0/0 gives NaN.
pub(crate) fn finished_blend(elapsed: f64, span: f64) -> f32 {
    if span <= 0.0 {
        return 1.0;
    }
    double_to_float((elapsed / span).clamp(0.0, 1.0))
}

/// Which form of a baseline a message carries (CLIENT-9.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BaselineForm {
    /// `svc_spawnbaseline` or `svc_spawnstatic`: id's.
    Id,
    /// `svc_spawnbaseline2` or `svc_spawnstatic2`: FitzQuake's, its bits first.
    Fitz,
}

impl BaselineForm {
    /// The form of the server command `cmd`.
    const fn of(cmd: i32) -> Self {
        match cmd {
            SVC_SPAWNBASELINE2 | SVC_SPAWNSTATIC2 => Self::Fitz,
            _ => Self::Id,
        }
    }
}

impl Reader<'_> {
    /// `CL_ParseBaseline (ent, version)` (CLIENT-1.3, CLIENT-9.4): a baseline's model, frame,
    /// colormap, skin, origin and angles, with FitzQuake's bits first and its alpha and scale
    /// last in the second form. A model past a list of `models` entries is refused.
    fn baseline(&mut self, form: BaselineForm, models: usize) -> Result<Baseline, ParseError> {
        let bits = match form {
            BaselineForm::Fitz => self.byte(),
            BaselineForm::Id => 0,
        };
        let model = if bits & B_LARGEMODEL != 0 {
            self.short() & SHORT_BITS
        } else {
            self.byte()
        };
        let modelindex = usize::try_from(model)
            .ok()
            .filter(|&m| m < models)
            .ok_or(ParseError::BadModel(model))?;
        let frame = if bits & B_LARGEFRAME != 0 {
            self.short() & SHORT_BITS
        } else {
            self.byte()
        };
        let colormap = self.byte();
        let skin = self.byte();
        let mut origin = [0.0; AXES];
        let mut angles = [0.0; AXES];
        for (o, a) in origin.iter_mut().zip(angles.iter_mut()) {
            *o = self.coord();
            *a = self.angle();
        }
        Ok(Baseline {
            origin,
            angles,
            modelindex,
            frame,
            colormap,
            skin,
            effects: 0,
            alpha: if bits & B_ALPHA != 0 {
                EntAlpha::from_byte(self.byte_u8())
            } else {
                EntAlpha::DEFAULT
            },
            scale: if bits & B_SCALE != 0 {
                EntScale::from_byte(self.byte_u8())
            } else {
                EntScale::DEFAULT
            },
        })
    }
}

impl Entity {
    /// `R_SetupAliasFrame` (CLIENT-7.3): the poses the entity blends this frame, `lerp.models`
    /// its `r_lerpmodels`.
    fn setup_alias_frame(&mut self, model: &ModelInfo, time: f32, lerp: LerpSettings) -> PoseBlend {
        let lerp_models = lerp.models;
        let frame = model
            .frame(usize::try_from(self.frame).unwrap_or(usize::MAX))
            .unwrap_or(FrameInfo {
                first_pose: 0,
                poses: 1,
                interval: 0.0,
            });
        let mut posenum = frame.first_pose;
        let numposes = frame.poses;
        if numposes > 1 {
            self.lerp.time = frame.interval;
            let step = double_to_int(f64::from(time / self.lerp.time));
            let step = usize::try_from(step).unwrap_or(0);
            posenum = posenum.saturating_add(step.checked_rem(numposes).unwrap_or(0));
        } else {
            self.lerp.time = CLIENT_LERP_SINGLE_POSE;
        }
        if self.lerpflags.reset_anim {
            self.lerp.start = 0.0;
            self.lerp.previous_pose = posenum;
            self.lerp.current_pose = posenum;
            self.lerpflags.reset_anim = false;
        } else if self.lerp.current_pose != posenum {
            if self.lerpflags.reset_anim2 {
                self.lerp.start = 0.0;
                self.lerp.previous_pose = posenum;
                self.lerp.current_pose = posenum;
                self.lerpflags.reset_anim2 = false;
            } else {
                self.lerp.start = f64::from(time);
                self.lerp.previous_pose = self.lerp.current_pose;
                self.lerp.current_pose = posenum;
            }
        }
        if lerp_models && !model.nolerp {
            // CLIENT-9.5: "if (e->lerpflags & LERP_FINISH && numposes == 1)", over the span to
            // the time the server gave.
            let span = match self.lerpflags.finish {
                Some(finish) if numposes == 1 => f64::from(finish) - self.lerp.start,
                _ => f64::from(self.lerp.time),
            };
            let elapsed = f64::from(double_to_float(f64::from(time) - self.lerp.start));
            let blend = finished_blend(elapsed, span);
            #[expect(
                clippy::float_cmp,
                reason = "spec CLIENT-7.3: a blend of exactly 1 makes the previous pose the current"
            )]
            if blend == 1.0 {
                self.lerp.previous_pose = self.lerp.current_pose;
            }
            PoseBlend {
                previous: self.lerp.previous_pose,
                current: self.lerp.current_pose,
                blend,
            }
        } else {
            PoseBlend {
                previous: posenum,
                current: posenum,
                blend: 1.0,
            }
        }
    }

    /// `R_SetupEntityTransform` (CLIENT-7.4): where the entity is drawn this frame, `lerp.moves`
    /// its `r_lerpmove`.
    fn setup_transform(&mut self, time: f32, lerp: LerpSettings) -> ([f32; 3], [f32; 3]) {
        if self.lerpflags.reset_move {
            self.lerp.move_start = 0.0;
            self.lerp.previous_origin = self.origin;
            self.lerp.current_origin = self.origin;
            self.lerp.previous_angles = self.angles;
            self.lerp.current_angles = self.angles;
            self.lerpflags.reset_move = false;
        } else if self.moved() {
            self.lerp.move_start = f64::from(time);
            self.lerp.previous_origin = self.lerp.current_origin;
            self.lerp.current_origin = self.origin;
            self.lerp.previous_angles = self.lerp.current_angles;
            self.lerp.current_angles = self.angles;
        }
        if lerp.moves && self.lerpflags.movestep {
            // CLIENT-9.5: over the span to `lerpfinish` with `LERP_FINISH`.
            let span = match self.lerpflags.finish {
                Some(finish) => f64::from(finish) - self.lerp.move_start,
                None => f64::from(CLIENT_LERP_MOVE_TIME),
            };
            let elapsed = f64::from(double_to_float(f64::from(time) - self.lerp.move_start));
            let blend = finished_blend(elapsed, span);
            let mut origin = [0.0; AXES];
            let mut angles = [0.0; AXES];
            for i in 0..AXES {
                let (Some(o), Some(p), Some(c)) = (
                    origin.get_mut(i),
                    self.lerp.previous_origin.get(i),
                    self.lerp.current_origin.get(i),
                ) else {
                    break;
                };
                *o = p + (c - p) * blend;
                let (Some(a), Some(p), Some(c)) = (
                    angles.get_mut(i),
                    self.lerp.previous_angles.get(i),
                    self.lerp.current_angles.get(i),
                ) else {
                    break;
                };
                let mut d = c - p;
                if d > HALF_TURN {
                    d -= FULL_TURN;
                }
                if d < -HALF_TURN {
                    d += FULL_TURN;
                }
                *a = p + d * blend;
            }
            (origin, angles)
        } else {
            (self.origin, self.angles)
        }
    }

    /// `VectorCompare`: whether the origin or the angles differ from the current lerp targets
    /// exactly (CLIENT-7.4).
    #[expect(
        clippy::float_cmp,
        reason = "spec CLIENT-7.4: an origin or angles that differ at all start a new move lerp"
    )]
    fn moved(&self) -> bool {
        self.origin != self.lerp.current_origin || self.angles != self.lerp.current_angles
    }
}
