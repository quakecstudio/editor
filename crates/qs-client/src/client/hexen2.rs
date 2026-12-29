// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_parse.c, CL_EntityNum, CL_ParseStartSoundPacket, CL_ParseServerInfo, CL_ParseUpdate, CL_ParseBaseline, CL_ParseClientdata, CL_ParseStatic, CL_ParseStaticSound, CL_Plaque, CL_ParticleExplosion, CL_ParseRainEffect, CL_ParseServerMessage
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_main.c, CL_ClearState
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_inlude.c, CL_SetupIntermission
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_effect.c, CL_ClearEffects, CL_ParseEffect, CL_EndEffect
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_tent.c, CL_ClearTEnts, CL_ParseTEnt, ParseStream, NewStream
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/r_part.c, R_ParseParticleEffect2, R_ParseParticleEffect3, R_ParseParticleEffect4
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/msg_io.c, MSG_ReadString
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_DrawViewModel

//! Hexen II's client (`docs/spec/hexen2.md`, H2-18): protocol 19's messages read into the
//! client's state as `engine/hexen2/cl_parse.c` reads them. The entity slots, the scores, the
//! lights, the sounds and the view are Quake's; what Hexen II adds is kept in [`Hexen2`]: the
//! frames an entity update is read against, each entity's scale, draw flags, absolute light and
//! colour shade, the inventory, the effects, the streams and the particles.

use qc_builtins::hexen2_effects::H2_MAX_EFFECTS;
use qc_edict::SoundEntity;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_bsp::Bsp;
use qs_sim::protocol::hexen2::{
    InvWire, MAX_CLIENT_STATES, PROTOCOL_RAVEN_111, PROTOCOL_RAVEN_112, PROTOCOL_UQE_113,
    SC1_FIELDS, SC1_INV, SC2_FIELDS, SC2_OBJECTIVES, SND_OVERFLOW, SND_OVERFLOW2, SU_IDEALROLL,
    SVC_CLEAR_EDICTS, SVC_CLEAR_VIEW_FLAGS, SVC_END_EFFECT, SVC_MIDI_NAME, SVC_MOD_NAME,
    SVC_PARTICLE_EXPLOSION, SVC_PARTICLE2, SVC_PARTICLE3, SVC_PARTICLE4, SVC_PLAQUE,
    SVC_RAINEFFECT, SVC_REFERENCE, SVC_SET_VIEW_FLAGS, SVC_SET_VIEW_TINT, SVC_SETANGLE_INTERPOLATE,
    SVC_SKYBOX, SVC_SOUND_UPDATE_POS, SVC_START_EFFECT, SVC_TOGGLE_STATBAR, SVC_UPDATE_INV,
    SVC_UPDATE_KINGOFHILL, SVC_UPDATECLASS,
};
use qs_sim::{BarCommand, UserCmd};
use qs_units::{Axis, Vec3};
use qs_vfs::{Hexen2Edition, MissionPack};

use super::{
    CLIENT_MAX_BEAMS, CLIENT_MAX_DLIGHTS, CLIENT_MAX_TEMP_ENTITIES, GameState,
    PARTICLE_DIRECTION_STEP, PARTICLE_EXPLOSION_MARKER, SVC_CDTRACK, SVC_CENTERPRINT,
    SVC_CLIENTDATA, SVC_DAMAGE, SVC_DISCONNECT, SVC_FOUNDSECRET, SVC_INTERMISSION,
    SVC_KILLEDMONSTER, SVC_LIGHTSTYLE, SVC_NOP, SVC_PARTICLE, SVC_PRINT, SVC_SERVERINFO,
    SVC_SETANGLE, SVC_SETPAUSE, SVC_SETVIEW, SVC_SIGNONNUM, SVC_SOUND, SVC_SPAWNBASELINE,
    SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STOPSOUND, SVC_STUFFTEXT, SVC_TEMP_ENTITY, SVC_TIME,
    SVC_UPDATECOLORS, SVC_UPDATEFRAGS, SVC_UPDATENAME, SVC_UPDATESTAT, SVC_VERSION,
};
use super::{
    CLIENT_MAX_EDICTS, Client, ClientLimits, Event, Footing, Hit, MissionPacks, ParseError,
    SND_ATTENUATION, SND_PACKET_ATTENUATION, SND_PACKET_VOLUME, SND_VOLUME, SOUND_ATTENUATION_STEP,
    SOUND_CHANNEL_MASK, SOUND_CHANNEL_SHIFT, SOUND_VOLUME_FULL, SU_ARMOR, SU_IDEALPITCH,
    SU_INWATER, SU_ONGROUND, SU_PUNCH1, SU_VELOCITY1, SU_VIEWHEIGHT, SU_WEAPON, SU_WEAPONFRAME,
    Score, SoundRef, SoundStart, U_SIGNAL, U_SIGNAL_BITS, VELOCITY_STEP, stat,
};
use crate::client::GameStateMut;
use crate::console::KeyDest;
use crate::entity::Entity;
use crate::hud::{BarOutcome, BarState};
use crate::light::{StyleScale, light_point};
use crate::message::{Reader, StringEnd};
use crate::models::{Models, Random};
use crate::particles::EXPLOSION_PARTICLES;
use crate::particles::hexen2::q_sqrt;
use crate::particles::hexen2::{H2_TRANSLUCENT, Hexen2ParticleType, Hexen2Particles};
use crate::scene::{ClassSkin, DrawLooks, ParticleShade, ParticleSprite, SceneParticle, Wearing};
use crate::view::{AXES, Dialect, FULL_TURN, HALF_TURN};

/// `((int)p->color) & 0x01ff`: a particle's colour as GL draws it (H2-19.12).
const H2_PARTICLE_COLOR_MASK: i32 = 0x01ff;

mod bar;
mod effect_run;
mod effects;
mod frames;
mod relink;
mod stream_run;
#[cfg(test)]
mod tests;

pub(super) use self::bar::BarFrame;
pub use self::bar::{BarSettings, BarTexts};
pub use self::effect_run::{Chunks, EffectEntity, EffectEntityId, EffectRun, FlashWay};
use self::effect_run::{EffectSlot, H2_MAX_EFFECT_ENTITIES};
pub use self::effects::{ClientEffect, Stream, StreamKind, StreamOwner};
use self::frames::{Build, Frame};
pub use self::relink::{DynamicLightSettings, ExtraLights, LightColors};
pub(super) use self::relink::{H2_EF_NODRAW, H2_ROTATE_PHASE, H2_ROTATE_SPEED};

/// `MAX_MODELS`, "Sent over the net as a word" (H2-18.2).
pub const H2_MAX_MODELS: usize = 512;
/// `MAX_SOUNDS`, `MAX_SOUNDS_H2MP` (H2-18.2).
pub const H2_MAX_SOUNDS: usize = 512;
/// `R_DrawViewModel`'s "`if (j < 24) j = 24; // always give some light on gun`" (H2-17.8).
const VIEW_MODEL_LEAST_LIGHT: i32 = 24;
/// `R_DrawViewModel`'s clamp, "`if (r_viewlighting.ambientlight > 128)`" (H2-17.8).
const VIEW_MODEL_MOST_LIGHT: i32 = 128;
/// `MAX_SOUNDS_OLD`, what `SND_OVERFLOW` adds (H2-18.6).
const MAX_SOUNDS_OLD: i32 = 256;
/// `MAX_SOUNDS_H2MP`, what `SND_OVERFLOW2` adds (H2-18.6).
const MAX_SOUNDS_H2MP: i32 = 512;
/// `MAX_STATIC_ENTITIES`, "torches, etc" (H2-18.5).
pub const H2_MAX_STATIC_ENTITIES: usize = 256;
/// `MAX_SCOREBOARDNAME`, which `q_strlcpy` keeps a name to with its NUL (H2-18.9).
const SCOREBOARD_NAME: usize = 32;
/// `MAX_STYLESTRING`, which `q_strlcpy` keeps a light style to with its NUL (H2-18.9).
const STYLE_STRING: usize = 64;
/// `cl.midi_name[128]` (H2-18.9).
const MIDI_NAME: usize = 128;
/// `cl.puzzle_pieces[8][10]`, each `"%.9s"` of the name sent (H2-18.10).
const PUZZLE_PIECES: usize = 8;
/// `"%.9s"`.
const PUZZLE_NAME: usize = 9;
/// `GAME_DEATHMATCH`, the game type whose serverinfo carries the king of the hill (H2-18.2).
const GAME_DEATHMATCH: i32 = 1;
/// `CL_ClearState`: "`cl.current_frame = cl.current_sequence = 99;`" (H2-18.7).
const CLEARED_FRAME: u8 = 99;
/// `CL_ClearState`: "`cl.reference_frame = cl.last_frame = cl.last_sequence = 199;`".
const CLEARED_REFERENCE: u8 = 199;
/// `BE_ON`, the baseline flag of an entity the last frame had (H2-18.7).
pub const BE_ON: u8 = 1;
/// `MLS_MASKIN`, `MLS_MASKOUT` and `MLS_POWERMODE`, `engine/hexen2/quakedef.h`: the draw
/// flags' model light style, the rest, and the style of a powered-up player (H2-25.9).
const MLS_MASKIN: u8 = 7;
const MLS_MASKOUT: u8 = 248;
const MLS_POWERMODE: u8 = 2;
/// `svc_setangle_interpolate`'s "8 step interpolation" (H2-18.9).
const ANGLE_STEPS: f32 = 8.0;
/// `MAX_STREAMS` (H2-18.12).
const MAX_STREAMS: usize = 32;
/// Where each byte of an `svc_update_inv` mask goes: "`sc1 |= ((int)MSG_ReadByte())<<8;`".
const MASK_SHIFTS: [u32; 4] = [0, 8, 16, 24];
/// `for (i = 0; i < 3; i++)`'s `i` after the loop, which `CL_ParseClientdata` compares the
/// items with: "`if (bits & SU_ITEMS)`" is commented out (H2-18.4).
const STALE_ITEMS: i32 = 3;

impl ClientLimits {
    /// uHexen2's, `engine/hexen2/client.h` (H2-18.5): `MAX_STATIC_ENTITIES 256`,
    /// `MAX_VISEDICTS 256`, `MAX_DLIGHTS 32`; Quake's beams and temporary entities, which no
    /// Hexen II message starts.
    pub const HEXEN2: Self = Self {
        edicts: CLIENT_MAX_EDICTS,
        models: H2_MAX_MODELS,
        sounds: H2_MAX_SOUNDS,
        statics: H2_MAX_STATIC_ENTITIES,
        visedicts: super::CLIENT_MAX_VISEDICTS,
        dlights: CLIENT_MAX_DLIGHTS,
        beams: CLIENT_MAX_BEAMS,
        temp_entities: CLIENT_MAX_TEMP_ENTITIES,
    };
}

/// What a Hexen II entity carries beyond Quake's (H2-18.3): `scale`, `drawflags`, `abslight`,
/// each a byte, and the colormap byte, which the client keeps as `colorshade`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looks {
    /// `scale`, a hundredth of the model's size.
    pub scale: u8,
    /// `drawflags`.
    pub drawflags: u8,
    /// `abslight`, of 255.
    pub abslight: u8,
    /// `colorshade`, the colormap byte; 0 draws the model in its own or its player's colours.
    pub colorshade: u8,
}

impl Looks {
    /// The looks as the renderer draws them.
    #[must_use]
    pub fn draw(self) -> DrawLooks {
        DrawLooks {
            scale: i32::from(self.scale),
            drawflags: i32::from(self.drawflags),
            abslight: i32::from(self.abslight),
            colorshade: self.colorshade,
        }
    }
}

/// One entity slot's Hexen II state beside Quake's [`Entity`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hexen2Entity {
    /// What it draws with now.
    pub looks: Looks,
    /// The baseline's scale, draw flags and absolute light; its colormap is Quake's
    /// [`Baseline::colormap`].
    pub baseline: Looks,
    /// `baseline.flags`: [`BE_ON`] while the frames have it.
    pub flags: u8,
}

/// A line of `strings.txt`, counted from 0, which a plaque or an intermission prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StringLine(usize);

impl StringLine {
    /// Line `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// The line's index.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// `CL_SetupIntermission`'s screen (H2-18.9): the message, how it is printed, the picture,
/// how long it lasts and the intermission after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntermissionScreen {
    /// `cl.message_index`, a line of `strings.txt`.
    pub message_index: StringLine,
    /// `cl.intermission_flags`, `INTERMISSION_*`.
    pub flags: i32,
    /// `cl.intermission_pic`.
    pub pic: &'static str,
    /// `cl.lasting_time`.
    pub lasting_time: i32,
    /// `cl.intermission_next`.
    pub next: i32,
}

/// `INTERMISSION_PRINT_WHITE`, `INTERMISSION_PRINT_DELAY`, `INTERMISSION_PRINT_TOP` and
/// `INTERMISSION_PRINT_TOPMOST`, `engine/hexen2/client.h`.
const PRINT_WHITE: i32 = 1 << 5;
const PRINT_DELAY: i32 = 1 << 6;
const PRINT_TOP: i32 = 1 << 3;
const PRINT_TOPMOST: i32 = 1 << 4;

/// `INTERMISSION_NOT_CONNECTED`, "`can not use cl.time, use realtime`", and
/// `INTERMISSION_NO_MENUS`, "`don't allow drawing the menus`", `engine/hexen2/client.h`.
pub(super) const NOT_CONNECTED: i32 = 1 << 0;
/// See [`NOT_CONNECTED`].
pub(super) const NO_MENUS: i32 = 1 << 1;

/// The intermission the menu starts, "`mission pack, displayed before first map`" (H2-27.6).
pub(super) const MENU_INTERMISSION: i32 = 12;

/// The intermissions that end the game, `CL_SetupIntermission`'s "`6 + 386 to 8 + 386 for
/// the finale`" (`gfx/end-1.lmp` to `gfx/end-3.lmp`), the bundle's own finale and the mission
/// pack's end (`gfx/mpend.lmp`) (AGPLAY-2.3).
pub(super) const FINALES: core::ops::RangeInclusive<i32> = 6..=10;

/// The intermission the bundle shows for the first, "finale for the bundle (oem) version".
const OEM_INTERMISSION: i32 = 9;

/// `CL_SetupIntermission`'s screens by intermission number from 1: the
/// message `1 + 394` to `4 + 394`, 408 for the demo, `6 + 386` to `8 + 386` for the finale,
/// 391, 538 and 545; and 561 for 12, which only the menu starts, with no server (H2-27.6).
const SCREENS: [IntermissionScreen; 12] = [
    IntermissionScreen::new(395, 0, "gfx/meso.lmp", 0, 0),
    IntermissionScreen::new(396, 0, "gfx/egypt.lmp", 0, 0),
    IntermissionScreen::new(397, 0, "gfx/roman.lmp", 0, 0),
    IntermissionScreen::new(398, 0, "gfx/castle.lmp", 0, 0),
    IntermissionScreen::new(408, 0, "gfx/castle.lmp", 0, 0),
    IntermissionScreen::new(
        392,
        PRINT_DELAY | PRINT_WHITE | PRINT_TOP,
        "gfx/end-1.lmp",
        15,
        7,
    ),
    IntermissionScreen::new(
        393,
        PRINT_DELAY | PRINT_WHITE | PRINT_TOP,
        "gfx/end-2.lmp",
        15,
        8,
    ),
    IntermissionScreen::new(
        394,
        PRINT_WHITE | PRINT_DELAY | PRINT_TOPMOST,
        "gfx/end-3.lmp",
        0,
        0,
    ),
    IntermissionScreen::new(391, PRINT_WHITE, "gfx/castle.lmp", 0, 0),
    IntermissionScreen::new(538, 0, "gfx/mpend.lmp", 0, 0),
    IntermissionScreen::new(545, 0, "gfx/mpmid.lmp", 0, 0),
    IntermissionScreen::new(561, NOT_CONNECTED | NO_MENUS, "gfx/end-3.lmp", 0, 0),
];

impl IntermissionScreen {
    const fn new(
        message_index: usize,
        flags: i32,
        pic: &'static str,
        lasting_time: i32,
        next: i32,
    ) -> Self {
        Self {
            message_index: StringLine::new(message_index),
            flags,
            pic,
            lasting_time,
            next,
        }
    }

    /// The screen of intermission `number`, `None` for `CL_SetupIntermission`'s "Bad
    /// intermission number".
    fn of(number: i32) -> Option<Self> {
        usize::try_from(number)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| SCREENS.get(i))
            .copied()
    }
}

/// Whether the mission pack's intro, the demo `t9`, is playing, `intro_playing` (H2-24.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intro {
    /// No intro is playing.
    #[default]
    Absent,
    /// It is: its prints are dropped and its centre prints are drawn as plaques at the
    /// bottom of the screen.
    Playing,
}

/// A Hexen II client's own state (H2-18): what `client_state_t` and `cl_parse.c`'s globals
/// hold beyond Quake's.
#[derive(Clone, Debug, PartialEq)]
pub struct Hexen2 {
    /// `cl_protocol`, which `CL_ClearState` keeps.
    protocol: i32,
    /// `sv_kingofhill`, which `CL_ClearState` keeps.
    king_of_hill: i32,
    /// The edition the client runs, whose `oem` setting `CL_SetupIntermission` reads.
    edition: Hexen2Edition,
    /// `cl.frames`: 0 the base, 1 the frame being built, 2 the two merged.
    frames: [Frame; 3],
    need_build: Build,
    current_frame: u8,
    last_frame: u8,
    reference_frame: u8,
    current_sequence: u8,
    last_sequence: u8,
    /// `cl.RemoveList` and `cl.NumToRemove`.
    remove_list: [i32; MAX_CLIENT_STATES],
    num_to_remove: i32,
    /// Each entity slot's Hexen II state, beside the client's entities.
    entities: Vec<Hexen2Entity>,
    /// Each static entity's looks, beside the client's statics.
    statics: Vec<Looks>,
    /// `cl.idealroll`.
    idealroll: f32,
    /// `cl.v`'s fields `svc_update_inv` sends, by [`SC1_FIELDS`] and [`SC2_FIELDS`].
    sc1: [f32; SC1_FIELDS.len()],
    sc2: [f32; SC2_FIELDS.len()],
    /// `cl.puzzle_pieces`.
    puzzle_pieces: [Vec<u8>; PUZZLE_PIECES],
    /// `cl.info_mask` and `cl.info_mask2`, the mission pack's objectives.
    info_masks: [u32; 2],
    /// `cl.midi_name`.
    midi_name: Vec<u8>,
    /// `cl.viewent.drawflags` and `cl.viewent.colorshade`.
    view_drawflags: u8,
    view_colorshade: u8,
    /// Each score's `playerclass`.
    classes: Vec<u8>,
    /// Whether the game has Portal of Praevus, `GAME_PORTALS` (H2-8.8).
    mission_pack: MissionPack,
    /// `intro_playing`, a global `CL_ClearState` keeps.
    intro: Intro,
    /// `cl.Effects`.
    effects: Vec<ClientEffect>,
    /// `cl_Streams`.
    streams: [Stream; MAX_STREAMS],
    /// The plaque, a line of `strings.txt` counted from 0, `None` for none (`SCR_SetPlaqueMessage`).
    plaque: Option<StringLine>,
    /// The intermission's screen.
    intermission: Option<IntermissionScreen>,
    /// The particles, `r_part.c`'s (H2-19).
    pub(super) particles: Hexen2Particles,
    /// `EffectEntities` and `EntityUsed`: the entities the effects draw (H2-21.2).
    effect_entities: Vec<Option<EffectEntity>>,
    /// `r_origin`, the last frame's view origin, which the snow reads (H2-21.4).
    view_origin: Vec3,
    /// The status bar's state and `cl`'s inventory (H2-23).
    bar: BarState,
    /// What `Inv_Update` sent last, which the next move carries, `clc_inv_select`.
    selection: Option<u8>,
    /// The files the status bar reads.
    texts: BarTexts,
    /// The settings the status bar reads.
    bar_settings: BarSettings,
    /// A `Host_Error` the screen raised as it was drawn, which the next frame returns.
    screen_error: Option<ParseError>,
}

/// `MAX_PLAYER_CLASS` and `PORTALS_EXTRA_CLASSES`: the classes with the mission pack, and how
/// many of them only it has (H2-22.9).
const MAX_PLAYER_CLASS: u8 = 5;
const PORTALS_EXTRA_CLASSES: u8 = 1;

impl Hexen2 {
    /// A client of `edition`, with or without the mission pack, that has read nothing,
    /// `CL_ClearState` with protocol 19 (H2-18.7).
    #[must_use]
    pub fn new(edition: Hexen2Edition, mission_pack: MissionPack) -> Self {
        Self {
            protocol: PROTOCOL_RAVEN_112,
            king_of_hill: 0,
            edition,
            frames: [Frame::default(), Frame::default(), Frame::default()],
            need_build: Build::Fresh,
            current_frame: CLEARED_FRAME,
            current_sequence: CLEARED_FRAME,
            last_frame: CLEARED_REFERENCE,
            reference_frame: CLEARED_REFERENCE,
            last_sequence: CLEARED_REFERENCE,
            remove_list: [0; MAX_CLIENT_STATES],
            num_to_remove: 0,
            entities: Vec::new(),
            statics: Vec::new(),
            idealroll: 0.0,
            sc1: [0.0; SC1_FIELDS.len()],
            sc2: [0.0; SC2_FIELDS.len()],
            puzzle_pieces: Default::default(),
            info_masks: [0; 2],
            midi_name: Vec::new(),
            view_drawflags: 0,
            view_colorshade: 0,
            classes: Vec::new(),
            mission_pack,
            intro: Intro::Absent,
            effects: vec![ClientEffect::default(); H2_MAX_EFFECTS],
            streams: [Stream::default(); MAX_STREAMS],
            plaque: None,
            intermission: None,
            particles: Hexen2Particles::default(),
            effect_entities: vec![None; H2_MAX_EFFECT_ENTITIES],
            view_origin: Vec3::from([0.0; AXES]),
            bar: BarState::new(),
            selection: None,
            texts: BarTexts::default(),
            bar_settings: BarSettings::default(),
            screen_error: None,
        }
    }

    /// `CL_ClearState`'s wipe of `cl`, the effects and the streams: everything but
    /// `sv_kingofhill`, which is not `cl`'s. `cl_protocol` is not `cl`'s either, but the
    /// serverinfo that clears sets it next.
    fn cleared(&self) -> Self {
        let mut particles = self.particles.clone();
        particles.clear();
        // `sbar.c`'s statics outlast `cl`; `SB_InvReset` empties `cl`'s inventory.
        let mut bar = self.bar.clone();
        bar.reset_inventory();
        Self {
            king_of_hill: self.king_of_hill,
            particles,
            bar,
            texts: self.texts.clone(),
            bar_settings: self.bar_settings,
            intro: self.intro,
            ..Self::new(self.edition, self.mission_pack)
        }
    }

    /// `CL_SetupIntermission (number)` (H2-18.9): the bundle's first intermission its own,
    /// "`if (oem.integer && num == 1) cl.intermission = 9;`", and the screen of the number
    /// set up. The number is `cl.intermission`.
    ///
    /// # Errors
    ///
    /// [`ParseError::Intermission`] for a number with no screen, "`Bad intermission
    /// number`".
    pub(super) fn setup_intermission(&mut self, number: i32) -> Result<i32, ParseError> {
        let number = match (self.edition, number) {
            (Hexen2Edition::Oem, 1) => OEM_INTERMISSION,
            (_, number) => number,
        };
        let screen = IntermissionScreen::of(number).ok_or(ParseError::Intermission(number))?;
        self.intermission = Some(screen);
        Ok(number)
    }

    /// The `Host_Error` the screen raised as it was drawn, taken.
    pub(super) const fn take_screen_error(&mut self) -> Option<ParseError> {
        self.screen_error.take()
    }

    /// The edition it runs.
    #[must_use]
    pub const fn edition(&self) -> Hexen2Edition {
        self.edition
    }

    /// The protocol the server named, `cl_protocol`.
    #[must_use]
    pub const fn protocol(&self) -> i32 {
        self.protocol
    }

    /// `sv_kingofhill`: the king of the hill's entity number less 1.
    #[must_use]
    pub const fn king_of_hill(&self) -> i32 {
        self.king_of_hill
    }

    /// Entity `n`'s Hexen II state, `None` for a slot the client has not reached.
    #[must_use]
    pub fn entity(&self, n: usize) -> Option<&Hexen2Entity> {
        self.entities.get(n)
    }

    /// Static entity `n`'s looks.
    #[must_use]
    pub fn static_looks(&self, n: usize) -> Option<Looks> {
        self.statics.get(n).copied()
    }

    /// `cl.idealroll`.
    #[must_use]
    pub const fn idealroll(&self) -> f32 {
        self.idealroll
    }

    /// The field `name` of the player's edict as `svc_update_inv` last sent it, `None` for a
    /// name it does not send as a number.
    #[must_use]
    pub fn inventory(&self, name: &str) -> Option<f32> {
        let find = |fields: &[(&str, InvWire)], values: &[f32]| {
            fields
                .iter()
                .zip(values)
                .find(|((field, wire), _)| *field == name && *wire != InvWire::Text)
                .map(|(_, &value)| value)
        };
        find(&SC1_FIELDS, &self.sc1).or_else(|| find(&SC2_FIELDS, &self.sc2))
    }

    /// `cl.puzzle_pieces`: each piece's name, at most 9 bytes.
    #[must_use]
    pub const fn puzzle_pieces(&self) -> &[Vec<u8>; PUZZLE_PIECES] {
        &self.puzzle_pieces
    }

    /// `cl.info_mask` and `cl.info_mask2`.
    #[must_use]
    pub const fn info_masks(&self) -> [u32; 2] {
        self.info_masks
    }

    /// `cl.midi_name`.
    #[must_use]
    pub fn midi_name(&self) -> &[u8] {
        &self.midi_name
    }

    /// `cl.viewent.drawflags` and `cl.viewent.colorshade`.
    #[must_use]
    pub const fn view_looks(&self) -> (u8, u8) {
        (self.view_drawflags, self.view_colorshade)
    }

    /// The draw flags `V_CalcRefdef` gives the view model (H2-25.9): the view's, its model
    /// light style replaced by `MLS_POWERMODE` when `viewentity` draws with it and by none
    /// else, "`view->drawflags = (view->drawflags & MLS_MASKOUT) | MLS_POWERMODE`".
    #[must_use]
    pub fn weapon_drawflags(&self, viewentity: usize) -> u8 {
        let player = self.entity(viewentity).map_or(0, |e| e.looks.drawflags);
        let style = if player & MLS_MASKIN == MLS_POWERMODE {
            MLS_POWERMODE
        } else {
            0
        };
        (self.view_drawflags & MLS_MASKOUT) | style
    }

    /// Whether the game has the mission pack (H2-8.8).
    #[must_use]
    pub const fn mission_pack(&self) -> MissionPack {
        self.mission_pack
    }

    /// Whether the mission pack's intro is playing (H2-24.6).
    #[must_use]
    pub const fn intro(&self) -> Intro {
        self.intro
    }

    /// Start or end the mission pack's intro (H2-24.6): `CL_PlayDemo_f` sets it for `t9`,
    /// `CL_StopPlayback` clears it.
    pub const fn set_intro(&mut self, intro: Intro) {
        self.intro = intro;
    }

    /// Each picture an intermission draws over the screen (H2-24.5), `Draw_CachePicNoTrans`'s.
    pub fn intermission_pictures() -> impl Iterator<Item = &'static str> {
        SCREENS.iter().map(|screen| screen.pic)
    }

    /// How the players wear their colours (H2-22.9): each slot's class skin, its texels
    /// "`if (playerclass >= 1 && playerclass <= s)`" its class's, else the first class's, for
    /// `s` "`MAX_PLAYER_CLASS`" with the mission pack and one fewer without.
    #[must_use]
    pub fn wearing(&self) -> Wearing {
        let classes = match self.mission_pack {
            MissionPack::Present => MAX_PLAYER_CLASS,
            MissionPack::Absent => MAX_PLAYER_CLASS - PORTALS_EXTRA_CLASSES,
        };
        Wearing::Classes(
            self.classes
                .iter()
                .map(|&class| {
                    (class != 0).then(|| ClassSkin {
                        class,
                        texels: if (1..=classes).contains(&class) {
                            class
                        } else {
                            1
                        },
                    })
                })
                .collect(),
        )
    }

    /// Score `n`'s player class.
    #[must_use]
    pub fn class(&self, n: usize) -> Option<u8> {
        self.classes.get(n).copied()
    }

    /// Effect slot `n`.
    #[must_use]
    pub fn effect(&self, n: usize) -> Option<ClientEffect> {
        self.effects.get(n).copied()
    }

    /// The streams.
    #[must_use]
    pub const fn streams(&self) -> &[Stream; MAX_STREAMS] {
        &self.streams
    }

    /// The plaque's line of `strings.txt`, counted from 0.
    #[must_use]
    pub const fn plaque(&self) -> Option<StringLine> {
        self.plaque
    }

    /// The intermission's screen.
    #[must_use]
    pub const fn intermission(&self) -> Option<IntermissionScreen> {
        self.intermission
    }

    /// Whether slot `i` is `BE_ON`, which keeps it when the latest message leaves it out
    /// (H2-20.1).
    pub(super) fn kept(&self, i: usize) -> bool {
        self.entities
            .get(i)
            .is_some_and(|slot| slot.flags & BE_ON != 0)
    }

    /// The particles (H2-19).
    #[must_use]
    pub const fn particles(&self) -> &Hexen2Particles {
        &self.particles
    }

    /// Entity `n`'s slot, made as the client's entities grow.
    /// The particles as GL's `R_DrawParticles` draws them, newest first (H2-19.12): the
    /// colour's int to 511, below 256 the palette's and above the translucent table's, a
    /// snowflake sized by a tenth of its count.
    pub(super) fn scene_particles(&self) -> Vec<SceneParticle> {
        self.particles
            .active()
            .iter()
            .rev()
            .map(|p| {
                let color = float_to_int(p.color) & H2_PARTICLE_COLOR_MASK;
                let (shade, index) = if color < H2_TRANSLUCENT {
                    (ParticleShade::Palette, color)
                } else {
                    (
                        ParticleShade::Translucent,
                        color.wrapping_sub(H2_TRANSLUCENT),
                    )
                };
                SceneParticle {
                    origin: p.origin,
                    color: u8::try_from(index).unwrap_or(0),
                    shade,
                    sprite: if p.kind == Hexen2ParticleType::Snow {
                        ParticleSprite::Flake(p.count)
                    } else {
                        ParticleSprite::Dot
                    },
                }
            })
            .collect()
    }

    fn slot_mut(&mut self, n: usize) -> Option<&mut Hexen2Entity> {
        while self.entities.len() <= n {
            self.entities.push(Hexen2Entity::default());
        }
        self.entities.get_mut(n)
    }

    /// `svc_update_inv` (H2-18.10): a test byte whose bits say which bytes of the two masks
    /// follow, then each field whose bit is set, then under a protocol above 18 the objectives.
    fn read_inventory(&mut self, r: &mut Reader<'_>) {
        let has = |mask: u32, bit: usize| {
            mask & 1_u32.wrapping_shl(u32::try_from(bit).unwrap_or(u32::MAX)) != 0
        };
        let test = u32::from(r.byte_u8());
        let mut masks = [0_u32; 2];
        let mut bit = 0_usize;
        for mask in &mut masks {
            for shift in MASK_SHIFTS {
                if has(test, bit) {
                    *mask |= u32::from(r.byte_u8()).wrapping_shl(shift);
                }
                bit = bit.saturating_add(1);
            }
        }
        let [sc1, sc2] = masks;
        for (bit, ((_, wire), value)) in SC1_FIELDS.iter().zip(&mut self.sc1).enumerate() {
            if has(sc1, bit) {
                r.inventory_field(*wire, value, None);
            }
        }
        let mut pieces = self.puzzle_pieces.iter_mut();
        for (bit, ((_, wire), value)) in SC2_FIELDS.iter().zip(&mut self.sc2).enumerate() {
            let piece = if *wire == InvWire::Text {
                pieces.next()
            } else {
                None
            };
            if has(sc2, bit) {
                r.inventory_field(*wire, value, piece);
            }
        }
        if self.protocol > PROTOCOL_RAVEN_111 {
            for (mask, info) in SC2_OBJECTIVES.into_iter().zip(&mut self.info_masks) {
                if sc2 & mask != 0 {
                    *info = u32::from_le_bytes(r.long().to_le_bytes());
                }
            }
        }
        // H2-23.4: "`if ((sc1 & SC1_INV) || (sc2 & SC2_INV)) SB_InvChanged();`", whose
        // `SC2_INV` is 0.
        if sc1 & SC1_INV != 0 {
            let counts = self.bar_values().counts;
            self.bar.inventory_changed(&counts);
            self.send_selection();
        }
    }
}

impl Reader<'_> {
    /// One `svc_update_inv` field as `wire` carries it into `value`, a puzzle piece's name kept to
    /// `"%.9s"` in `piece`.
    fn inventory_field(&mut self, wire: InvWire, value: &mut f32, piece: Option<&mut Vec<u8>>) {
        let r = self;
        match wire {
            InvWire::Byte | InvWire::EntityByte => *value = int_to_float(r.byte()),
            InvWire::Short => *value = int_to_float(r.short()),
            InvWire::Long => *value = int_to_float(r.long()),
            InvWire::Float => *value = r.float(),
            InvWire::Text => {
                let mut name = r.string();
                name.truncate(PUZZLE_NAME);
                if let Some(piece) = piece {
                    *piece = name;
                }
            }
        }
    }
}

/// `svc_setangle_interpolate`'s standardising of an angle, as written: one of 360 or more loses
/// its whole turns, any other gains one more than it has below 0, "`else if (compangles[j][i]
/// <= 360)`"; then one above 180 loses a turn and one below -180 gains one (H2-18.9).
fn standardize(angle: f32) -> f32 {
    let turns = |a: f32| int_to_float(float_to_int(a / FULL_TURN));
    let mut a = angle;
    if a >= FULL_TURN {
        a -= FULL_TURN * turns(a);
    } else {
        a += FULL_TURN * (1.0 + turns(-a));
    }
    if a > HALF_TURN {
        a -= FULL_TURN;
    } else if a < -HALF_TURN {
        a += FULL_TURN;
    }
    a
}

impl Client {
    /// A Hexen II client of `edition` with nothing connected (H2-18), keeping to uHexen2's
    /// limits.
    #[must_use]
    pub fn hexen2(edition: Hexen2Edition, mission_pack: MissionPack) -> Self {
        let mut client = Self::with_limits(MissionPacks::Standard, ClientLimits::HEXEN2);
        client.state = GameState::Hexen2(Box::new(Hexen2::new(edition, mission_pack)));
        client
    }

    /// The game it plays, by the state it holds.
    #[must_use]
    pub const fn progs_game(&self) -> qc_progs::Game {
        self.state.game()
    }

    /// Its game's own state.
    #[must_use]
    pub const fn game_state(&self) -> &GameState {
        &self.state
    }

    /// The font its console's text is in: Hexen II's for a Hexen II client (H2-24.7).
    #[must_use]
    pub const fn console_font(&self) -> crate::ConsoleFont {
        match self.state {
            GameState::Hexen2(_) => crate::ConsoleFont::Hexen2,
            GameState::Quake | GameState::QuakeWorld(_) => crate::ConsoleFont::Quake,
        }
    }

    /// Its game's own state to change; which game's stays as the client was made.
    pub fn game_state_mut(&mut self) -> GameStateMut<'_> {
        self.state.as_mut()
    }

    /// Its Hexen II state to change, `None` for a client of another game.
    #[cfg(test)]
    pub(crate) fn hexen2_state_mut(&mut self) -> Option<&mut Hexen2> {
        match self.game_state_mut() {
            GameStateMut::Hexen2(state) => Some(state),
            GameStateMut::Quake | GameStateMut::QuakeWorld(_) => None,
        }
    }

    /// Hexen II's status bar's settings (H2-23.8); nothing for another game's client.
    pub fn set_bar_settings(&mut self, settings: BarSettings) {
        if let Some(hexen2) = match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            hexen2.set_bar_settings(settings);
        }
    }

    /// One of Hexen II's status bar commands (H2-23.8, H2-24.4) while the keys go to `dest`;
    /// nothing for another game's client, which does not register them.
    pub fn bar_command(&mut self, command: BarCommand, dest: KeyDest) -> BarOutcome {
        let viewsize = float_to_int(self.settings.view.viewsize);
        let (time, intermission) = (self.clock.time, self.level.intermission);
        match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }
        .map_or_default(|hexen2| {
            hexen2.bar_command(command, (time, intermission), (viewsize, dest))
        })
    }

    /// Hexen II's `R_DrawViewModel` light at the view model the last scene placed (H2-17.8),
    /// kept as `cl.light_level` for the next move: `R_LightPoint` of `bsp` under `styles`,
    /// at least 24, each live dynamic light's reach added, "`add = dl->radius -
    /// VectorLengthFast(dist);`" when positive, or a dark light's "`add =
    /// VectorLengthFast(dist) + dl->radius;`" when negative, the length `Q_sqrt`'s, the `int`
    /// sum truncated after each, then kept within 0 and 128. With no view model the last
    /// level stays; Quake's client has none.
    pub fn measure_light_level(&mut self, bsp: &Bsp<'_>, styles: StyleScale<'_>) {
        let (Some(origin), Some(_)) = (
            self.drawn.view_model_origin,
            match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            },
        ) else {
            return;
        };
        let mut ambient = light_point(bsp, styles, origin).max(VIEW_MODEL_LEAST_LIGHT);
        for light in self
            .lights
            .slots
            .iter()
            .filter(|l| l.radius != 0.0 && l.die >= self.clock.time)
        {
            let dist = origin - light.origin;
            let length = q_sqrt(dist.dot(dist));
            let add = if light.radius > 0.0 {
                Some(light.radius - length).filter(|add| *add > 0.0)
            } else {
                Some(length + light.radius).filter(|add| *add < 0.0)
            };
            if let Some(add) = add {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_precision_loss,
                    reason = "spec H2-17.8: `ambientlight += add`, the int made a float and the \
                              sum stored back in the int"
                )]
                let sum = (ambient as f32 + add) as i32;
                ambient = sum;
            }
        }
        let clamped = ambient.clamp(0, VIEW_MODEL_MOST_LIGHT);
        self.drawn.light_level = u8::try_from(clamped).unwrap_or(u8::MAX);
    }

    /// The move's Hexen II parts (H2-17.6): the light at the player, "`cmd->lightlevel =
    /// cl.light_level;`" (`CL_SendMove`), and `clc_inv_select`, the inventory slot the
    /// status bar sent since the last move, taken, into `cmd`.
    pub fn select_into(&mut self, cmd: &mut UserCmd) {
        cmd.light_level = self.drawn.light_level;
        if let Some(selection) = match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }
        .and_then(Hexen2::take_selection)
        {
            cmd.inventory = Some(selection);
        }
    }

    /// `CL_EntityNum` with the Hexen II slot beside it.
    fn h2_entity_num(&mut self, h2: &mut Hexen2, num: i32) -> Result<usize, ParseError> {
        let n = self.entity_num(num)?;
        h2.slot_mut(n);
        Ok(n)
    }

    /// `CL_ParseServerMessage` (H2-18.1): each command of the message until its end, a byte
    /// with its high bit an entity update; a read past the end, or a command Hexen II does not
    /// read, is an error.
    pub(super) fn read_message_hexen2(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let Some(mut h2) = self.state.take_hexen2() else {
            return Ok(());
        };
        let read = self.read_hexen2_commands(&mut h2, bytes, models, rand, events);
        self.state = GameState::Hexen2(h2);
        read
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per server command, in cl_parse.c's order, reads best whole"
    )]
    fn read_hexen2_commands(
        &mut self,
        h2: &mut Hexen2,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        // "`cl.onground = false;	// unless the server says otherwise`"
        self.player.onground = Footing::InAir;
        let mut r = Reader::new(bytes).with_string_end(StringEnd::Nul);
        let mut stuffed = Vec::new();
        loop {
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if r.done() {
                self.run_stuffed_text(&stuffed, Dialect::Hexen2, events);
                return Ok(());
            }
            let cmd = r.byte();
            if cmd & U_SIGNAL != 0 {
                self.parse_update_hexen2(h2, &mut r, cmd & U_SIGNAL_BITS, rand)?;
                continue;
            }
            match cmd {
                SVC_NOP | SVC_TOGGLE_STATBAR => {}
                SVC_TIME => {
                    self.clock.messages[1] = self.clock.messages[0];
                    self.clock.messages[0] = r.float();
                }
                SVC_CLIENTDATA => {
                    let bits = r.short();
                    self.parse_clientdata_hexen2(h2, &mut r, bits);
                }
                SVC_VERSION => {
                    let v = r.long();
                    if !(PROTOCOL_RAVEN_111..=PROTOCOL_UQE_113).contains(&v) {
                        return Err(ParseError::ServerProtocol(v));
                    }
                    h2.protocol = v;
                    events.push(Event::Print(
                        format!("Server using protocol {v}\n").into_bytes(),
                    ));
                }
                SVC_DISCONNECT => {
                    self.run_stuffed_text(&stuffed, Dialect::Hexen2, events);
                    events.push(Event::StopAllSounds);
                    events.push(Event::Disconnect);
                    return Ok(());
                }
                SVC_PRINT => {
                    let text = r.string();
                    // H2-24.6: "`if (intro_playing) { MSG_ReadString (); break; }`".
                    if h2.intro == Intro::Absent {
                        events.push(Event::Print(text));
                    }
                }
                SVC_CENTERPRINT => events.push(Event::CenterPrint(r.string())),
                SVC_STUFFTEXT => stuffed.extend_from_slice(&r.string()),
                SVC_DAMAGE => {
                    let armor = r.byte();
                    let blood = r.byte();
                    let from = r.coords();
                    let entity = self
                        .entities
                        .get(self.level.viewentity)
                        .copied()
                        .unwrap_or_default();
                    let hit = Hit {
                        armor,
                        blood,
                        from,
                        origin: entity.origin,
                        angles: entity.angles,
                    };
                    self.view
                        .damage(self.clock.time, &hit, Dialect::Hexen2, &self.settings.view);
                }
                SVC_SERVERINFO => self.parse_serverinfo_hexen2(h2, &mut r, models, events)?,
                SVC_SETANGLE => self.player.viewangles = [r.angle(), r.angle(), r.angle()],
                SVC_SETANGLE_INTERPOLATE => {
                    let target = [r.angle(), r.angle(), r.angle()];
                    for (view, new) in self.player.viewangles.iter_mut().zip(target) {
                        let mut delta = standardize(new) - standardize(*view);
                        if delta > HALF_TURN {
                            delta -= FULL_TURN;
                        } else if delta < -HALF_TURN {
                            delta += FULL_TURN;
                        }
                        *view = standardize(*view + delta / ANGLE_STEPS);
                    }
                }
                SVC_SETVIEW => self.level.viewentity = usize::try_from(r.short()).unwrap_or(0),
                SVC_LIGHTSTYLE => {
                    let i = r.byte();
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.level.lightstyles.get_mut(i))
                        .ok_or(ParseError::LightStyle(i))?;
                    let mut style = r.string();
                    style.truncate(STYLE_STRING.saturating_sub(1));
                    *slot = style;
                }
                SVC_SOUND => {
                    if let Some(sound) = self.parse_sound_hexen2(&mut r)? {
                        events.push(Event::Sound(sound));
                    }
                }
                SVC_SOUND_UPDATE_POS => {
                    let channel = r.short();
                    let entity = channel >> SOUND_CHANNEL_SHIFT;
                    if usize::try_from(entity).is_ok_and(|e| e > CLIENT_MAX_EDICTS) {
                        return Err(ParseError::SoundEntity(entity));
                    }
                    let origin = r.coords();
                    events.push(Event::SoundPosition {
                        entity: SoundEntity::new(entity),
                        channel: channel & SOUND_CHANNEL_MASK,
                        origin,
                    });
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
                    let mut name = r.string();
                    name.truncate(SCOREBOARD_NAME.saturating_sub(1));
                    self.score_mut(i)?.name = name;
                }
                SVC_UPDATECLASS => {
                    let i = r.byte();
                    let class = r.byte_u8();
                    self.score_mut(i)?;
                    if let Some(slot) = usize::try_from(i).ok().and_then(|i| h2.classes.get_mut(i))
                    {
                        *slot = class;
                    }
                }
                SVC_UPDATEFRAGS => {
                    let i = r.byte();
                    let frags = r.short();
                    self.score_mut(i)?.frags = frags;
                }
                SVC_UPDATE_KINGOFHILL => h2.king_of_hill = r.short().wrapping_sub(1),
                SVC_UPDATECOLORS => {
                    let i = r.byte();
                    let colors = r.byte();
                    self.score_mut(i)?.colors = colors;
                }
                SVC_PARTICLE => {
                    let org = r.coords();
                    let dir = [r.char(), r.char(), r.char()]
                        .map(|c| double_to_float(f64::from(c) * PARTICLE_DIRECTION_STEP));
                    let msgcount = r.byte();
                    // The colour is read; Hexen II's R_RunParticleEffect does not use it.
                    r.byte();
                    let count = if msgcount == PARTICLE_EXPLOSION_MARKER {
                        EXPLOSION_PARTICLES
                    } else {
                        msgcount
                    };
                    h2.particles
                        .run_effect(rand, self.clock.time, org, Vec3::from(dir), count);
                }
                SVC_PARTICLE2 => {
                    let origin = r.coords();
                    let min = [r.float(), r.float(), r.float()];
                    let max = [r.float(), r.float(), r.float()];
                    let color = r.short();
                    let count = r.byte();
                    let effect = r.byte();
                    h2.particles.run_effect2(
                        rand,
                        (self.clock.time, origin),
                        (Vec3::from(min), Vec3::from(max)),
                        (color, effect, count),
                    );
                }
                SVC_PARTICLE3 => {
                    let origin = r.coords();
                    let size = [r.byte(), r.byte(), r.byte()].map(int_to_float);
                    let color = r.short();
                    let count = r.byte();
                    let effect = r.byte();
                    h2.particles.run_effect3(
                        rand,
                        (self.clock.time, origin),
                        Vec3::from(size),
                        (color, effect, count),
                    );
                }
                SVC_PARTICLE4 => {
                    let origin = r.coords();
                    let radius = int_to_float(r.byte());
                    let color = r.short();
                    let count = r.byte();
                    let effect = r.byte();
                    h2.particles.run_effect4(
                        rand,
                        (self.clock.time, origin),
                        radius,
                        (color, effect, count),
                    );
                }
                SVC_SPAWNBASELINE => {
                    let i = r.short();
                    let n = self.h2_entity_num(h2, i)?;
                    let (baseline, looks) = r.hexen2_baseline();
                    if let Some(entity) = self.entities.get_mut(n) {
                        entity.baseline = baseline;
                    }
                    if let Some(slot) = h2.entities.get_mut(n) {
                        slot.baseline = looks;
                    }
                }
                SVC_SPAWNSTATIC => self.parse_static_hexen2(h2, &mut r)?,
                SVC_RAINEFFECT => {
                    let origin = r.coords();
                    let size = r.coords();
                    let x_dir = float_to_int(r.angle());
                    let y_dir = float_to_int(r.angle());
                    let color = r.short();
                    let count = r.short();
                    h2.particles
                        .rain(
                            rand,
                            (self.clock.time, origin, size),
                            (x_dir, y_dir),
                            color,
                            count,
                        )
                        .map_err(ParseError::Particle)?;
                }
                SVC_TEMP_ENTITY => self.temp_entity_hexen2(h2, &mut r, rand, events)?,
                SVC_SETPAUSE => {
                    self.level.paused = r.byte() != 0;
                    events.push(Event::Pause(self.level.paused));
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
                    self.player.stats[stat::MONSTERS] =
                        self.player.stats[stat::MONSTERS].wrapping_add(1);
                }
                SVC_FOUNDSECRET => {
                    self.player.stats[stat::SECRETS] =
                        self.player.stats[stat::SECRETS].wrapping_add(1);
                }
                SVC_UPDATESTAT => {
                    let i = r.byte();
                    let value = r.long();
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.player.stats.get_mut(i))
                        .ok_or(ParseError::Stat(i))?;
                    *slot = value;
                }
                SVC_SPAWNSTATICSOUND => {
                    let origin = r.coords();
                    let sound = if h2.protocol == PROTOCOL_RAVEN_111 {
                        r.byte()
                    } else {
                        r.short()
                    };
                    let volume = r.byte();
                    let attenuation = r.byte();
                    events.push(Event::StaticSound {
                        origin,
                        sound: usize::try_from(sound).unwrap_or(0),
                        volume,
                        attenuation,
                    });
                }
                SVC_CDTRACK => {
                    self.level.cdtrack = (r.byte(), r.byte());
                    events.push(Event::CdTrack {
                        track: self.level.cdtrack.0,
                        loop_track: self.level.cdtrack.1,
                    });
                }
                SVC_MIDI_NAME => {
                    let mut name = r.string();
                    name.truncate(MIDI_NAME.saturating_sub(1));
                    h2.midi_name.clone_from(&name);
                    events.push(Event::Music(name));
                }
                SVC_INTERMISSION => {
                    self.level.intermission = h2.setup_intermission(r.byte())?;
                    self.level.completed_time = self.clock.time;
                }
                SVC_SET_VIEW_FLAGS => h2.view_drawflags |= r.byte_u8(),
                SVC_CLEAR_VIEW_FLAGS => h2.view_drawflags &= !r.byte_u8(),
                SVC_START_EFFECT => {
                    if let Some(index) = h2.read_effect(&mut r)? {
                        self.start_effect(h2, index, rand)?;
                    }
                }
                // H2-21.6: `CL_EndEffect`.
                SVC_END_EFFECT => {
                    let index = usize::try_from(r.byte()).unwrap_or(usize::MAX);
                    h2.free_effect(EffectSlot::new(index));
                }
                SVC_PLAQUE => {
                    let index = r.short();
                    h2.plaque = usize::try_from(index)
                        .ok()
                        .and_then(|i| i.checked_sub(1))
                        .map(StringLine::new);
                }
                SVC_PARTICLE_EXPLOSION => {
                    let origin = r.coords();
                    let color = r.short();
                    let radius = r.short();
                    let counter = r.short();
                    h2.particles
                        .colored_explosion(rand, (self.clock.time, origin), color, radius, counter)
                        .map_err(ParseError::Particle)?;
                }
                SVC_SET_VIEW_TINT => h2.view_colorshade = r.byte_u8(),
                SVC_REFERENCE => {
                    h2.read_reference(&mut r);
                    for slot in h2.entities.iter_mut().skip(1) {
                        slot.flags &= !BE_ON;
                    }
                    for (index, modelindex) in h2.base_entities() {
                        let n = self.h2_entity_num(h2, index)?;
                        if let Some(entity) = self.entities.get_mut(n) {
                            entity.model = usize::try_from(modelindex).unwrap_or(0);
                        }
                        if let Some(slot) = h2.entities.get_mut(n) {
                            slot.flags |= BE_ON;
                        }
                    }
                }
                SVC_CLEAR_EDICTS => {
                    for k in h2.read_clear_edicts(&mut r) {
                        let n = self.h2_entity_num(h2, k)?;
                        if let Some(slot) = h2.entities.get_mut(n) {
                            slot.flags &= !BE_ON;
                        }
                    }
                }
                SVC_UPDATE_INV => h2.read_inventory(&mut r),
                SVC_MOD_NAME | SVC_SKYBOX => {
                    drop(r.string());
                }
                other => return Err(ParseError::Illegible(other)),
            }
        }
    }

    /// `CL_ParseServerInfo` (H2-18.2): the client cleared; a protocol other than 18 to 20, or a
    /// count of clients outside 1 to 16, printed and the rest of the serverinfo not read; the
    /// king of the hill after a deathmatch's game type under a protocol above 18; the level and
    /// the precaches, at most 511 of each.
    fn parse_serverinfo_hexen2(
        &mut self,
        h2: &mut Hexen2,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.clear_state();
        *h2 = h2.cleared();
        let protocol = r.long();
        h2.protocol = protocol;
        if !(PROTOCOL_RAVEN_111..=PROTOCOL_UQE_113).contains(&protocol) {
            events.push(Event::Print(
                format!(
                    "\nServer returned version {protocol}, not {PROTOCOL_RAVEN_112} or \
                     {PROTOCOL_UQE_113}\n"
                )
                .into_bytes(),
            ));
            return Ok(());
        }
        let maxclients = r.byte();
        let Some(count) = usize::try_from(maxclients)
            .ok()
            .filter(|&n| (1..=super::CLIENT_MAX_SCOREBOARD).contains(&n))
        else {
            events.push(Event::Print(
                format!("Bad maxclients ({maxclients}) from server\n").into_bytes(),
            ));
            return Ok(());
        };
        self.level.maxclients = count;
        self.level.scores = vec![Score::default(); count];
        h2.classes = vec![0; count];
        self.level.gametype = r.byte();
        if self.level.gametype == GAME_DEATHMATCH && protocol > PROTOCOL_RAVEN_111 {
            h2.king_of_hill = r.short();
        }
        self.level.name = r.string();
        self.print_level(events);
        let Some(model_names) = r.precache_names(H2_MAX_MODELS) else {
            events.push(Event::Print(
                b"Server sent too many model precaches\n".to_vec(),
            ));
            return Ok(());
        };
        let Some(sound_names) = r.precache_names(H2_MAX_SOUNDS) else {
            events.push(Event::Print(
                b"Server sent too many sound precaches\n".to_vec(),
            ));
            return Ok(());
        };
        self.load_precaches(models, model_names, sound_names, events)?;
        self.load_client_models(models);
        h2.slot_mut(0);
        Ok(())
    }

    /// `CL_ParseClientdata (bits)` (H2-18.4): each field only when its bit is set, the rest
    /// left as they were; the items the stale loop counter, 3, which flashes bits 0 and 1
    /// once; the weapon a short.
    fn parse_clientdata_hexen2(&mut self, h2: &mut Hexen2, r: &mut Reader<'_>, bits: i32) {
        if bits & SU_VIEWHEIGHT != 0 {
            self.player.viewheight = int_to_float(r.char());
        }
        if bits & SU_IDEALPITCH != 0 {
            self.player.idealpitch = int_to_float(r.char());
        }
        if bits & SU_IDEALROLL != 0 {
            h2.idealroll = int_to_float(r.char());
        }
        self.player.mvelocity[1] = self.player.mvelocity[0];
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            if bits & (SU_PUNCH1 << i) != 0
                && let Some(p) = self.player.punchangle.get_mut(i)
            {
                *p = int_to_float(r.char());
            }
            if bits & (SU_VELOCITY1 << i) != 0 {
                self.player.mvelocity[0][axis] = int_to_float(r.char().wrapping_mul(VELOCITY_STEP));
            }
        }
        let items = STALE_ITEMS;
        if self.player.items != items {
            for (j, gettime) in self.player.item_gettime.iter_mut().enumerate() {
                let bit = 1_i32.wrapping_shl(u32::try_from(j).unwrap_or(0));
                if items & bit != 0 && self.player.items & bit == 0 {
                    *gettime = self.clock.time;
                }
            }
            self.player.items = items;
        }
        self.player.onground = if bits & SU_ONGROUND != 0 {
            Footing::OnGround
        } else {
            Footing::InAir
        };
        self.player.inwater = bits & SU_INWATER != 0;
        if bits & SU_WEAPONFRAME != 0 {
            self.player.stats[stat::WEAPONFRAME] = r.byte();
        }
        if bits & SU_ARMOR != 0 {
            self.player.stats[stat::ARMOR] = r.byte();
        }
        if bits & SU_WEAPON != 0 {
            self.player.stats[stat::WEAPON] = r.short();
        }
    }

    /// `CL_ParseStatic` (H2-18.5): at most 256, each read as a baseline and drawn as it.
    fn parse_static_hexen2(
        &mut self,
        h2: &mut Hexen2,
        r: &mut Reader<'_>,
    ) -> Result<(), ParseError> {
        if self.statics.len() >= self.limits.statics {
            return Err(ParseError::TooManyStatics);
        }
        let (baseline, looks) = r.hexen2_baseline();
        let mut ent = Entity::new();
        ent.baseline = baseline;
        ent.model = baseline.modelindex;
        ent.frame = baseline.frame;
        ent.colormap = 0;
        ent.skin = baseline.skin;
        ent.effects = baseline.effects;
        ent.origin = baseline.origin;
        ent.angles = baseline.angles;
        self.statics.push(ent);
        h2.statics.push(looks);
        self.level.efrags = None;
        Ok(())
    }

    /// `CL_ParseStartSoundPacket` (H2-18.6): the sound a byte, plus 256 with `SND_OVERFLOW`;
    /// one with `SND_OVERFLOW2` is not played and its position not read.
    fn parse_sound_hexen2(&mut self, r: &mut Reader<'_>) -> Result<Option<SoundStart>, ParseError> {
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
        let channel = r.short();
        let mut sound_num = r.byte();
        if field_mask & SND_OVERFLOW != 0 {
            sound_num = sound_num.wrapping_add(MAX_SOUNDS_OLD);
        }
        if field_mask & SND_OVERFLOW2 != 0 {
            let sound_num = sound_num.wrapping_add(MAX_SOUNDS_H2MP);
            self.counts.warnings.push(
                format!("CL_ParseStartSoundPacket: field_mask & SND_OVERFLOW2 ({sound_num})\n")
                    .into_bytes(),
            );
            return Ok(None);
        }
        let entity = channel >> SOUND_CHANNEL_SHIFT;
        if usize::try_from(entity).is_ok_and(|e| e > CLIENT_MAX_EDICTS) {
            return Err(ParseError::SoundEntity(entity));
        }
        let origin = r.coords();
        Ok(Some(SoundStart {
            entity: SoundEntity::new(entity),
            channel: channel & SOUND_CHANNEL_MASK,
            sound: SoundRef::Index(usize::try_from(sound_num).unwrap_or(0)),
            origin,
            volume: double_to_float(f64::from(volume) / SOUND_VOLUME_FULL),
            attenuation,
        }))
    }
}
