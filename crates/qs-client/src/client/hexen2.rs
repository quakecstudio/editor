// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_main.c, CL_ClearState
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_inlude.c, CL_SetupIntermission
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_effect.c, CL_ClearEffects, CL_ParseEffect, CL_EndEffect
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_tent.c, CL_ClearTEnts, CL_ParseTEnt, ParseStream, NewStream
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/msg_io.c, MSG_ReadString
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_DrawViewModel

//! Hexen II's client (`docs/spec/hexen2.md`, H2-18): protocol 19's messages read into the
//! client's state as `engine/hexen2/cl_parse.c` reads them. The entity slots, the scores, the
//! lights, the sounds and the view are Quake's; what Hexen II adds is kept in [`Hexen2`]: the
//! frames an entity update is read against, each entity's scale, draw flags, absolute light and
//! colour shade, the inventory, the effects, the streams and the particles.

use crate::view::{FULL_TURN, HALF_TURN};
use qc_vm::convert::{float_to_int, int_to_float};
use qs_bsp::Bsp;
use qs_sim::protocol::hexen2::{InvWire, PROTOCOL_RAVEN_112, SC1_FIELDS, SC2_FIELDS};
use qs_sim::{BarCommand, UserCmd};
use qs_vfs::{Hexen2Edition, MissionPack};

use super::{
    CLIENT_MAX_BEAMS, CLIENT_MAX_DLIGHTS, CLIENT_MAX_EDICTS, CLIENT_MAX_TEMP_ENTITIES, Client,
    ClientLimits, GameState, MissionPacks, ParseError,
};
use crate::client::GameStateMut;
use crate::console::KeyDest;
use crate::hud::BarOutcome;
use crate::light::{StyleScale, light_point};
use crate::particles::hexen2::{H2_TRANSLUCENT, Hexen2ParticleType, Hexen2Particles, q_sqrt};
use crate::scene::{ClassSkin, DrawLooks, ParticleShade, ParticleSprite, SceneParticle, Wearing};

/// `((int)p->color) & 0x01ff`: a particle's colour as GL draws it (H2-19.12).
const H2_PARTICLE_COLOR_MASK: i32 = 0x01ff;

mod bar;
mod effect_run;
mod effects;
mod frames;
mod inventory;
mod messages;
mod relink;
mod stream_run;
#[cfg(test)]
mod tests;

use self::bar::Bar;
pub(super) use self::bar::BarFrame;
pub use self::bar::{BarSettings, BarTexts};
pub use self::effect_run::{Chunks, EffectEntity, EffectEntityId, EffectRun, FlashWay};
use self::effects::Effects;
pub use self::effects::{ClientEffect, Stream, StreamKind, StreamOwner};
use self::frames::Deltas;
use self::inventory::Inventory;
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
/// `MAX_STATIC_ENTITIES`, "torches, etc" (H2-18.5).
pub const H2_MAX_STATIC_ENTITIES: usize = 256;
/// `MAX_SCOREBOARDNAME`, which `q_strlcpy` keeps a name to with its NUL (H2-18.9).
const SCOREBOARD_NAME: usize = 32;
/// `cl.puzzle_pieces[8][10]`, each `"%.9s"` of the name sent (H2-18.10).
const PUZZLE_PIECES: usize = 8;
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
    /// Each entity slot's Hexen II state, beside the client's entities.
    entities: Vec<Hexen2Entity>,
    /// Each static entity's looks, beside the client's statics.
    statics: Vec<Looks>,
    /// `cl.idealroll`.
    idealroll: f32,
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
    /// The plaque, a line of `strings.txt` counted from 0, `None` for none (`SCR_SetPlaqueMessage`).
    plaque: Option<StringLine>,
    /// The intermission's screen.
    intermission: Option<IntermissionScreen>,
    /// The particles, `r_part.c`'s (H2-19).
    pub(super) particles: Hexen2Particles,
    /// A `Host_Error` the screen raised as it was drawn, which the next frame returns.
    screen_error: Option<ParseError>,
    /// The frames the server's updates are read against.
    deltas: Deltas,
    /// The client effects and the streams that run.
    effects: Effects,
    /// The status bar.
    bar: Bar,
    /// The player's edict as the server last sent it.
    inventory: Inventory,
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
            entities: Vec::new(),
            statics: Vec::new(),
            idealroll: 0.0,
            midi_name: Vec::new(),
            view_drawflags: 0,
            view_colorshade: 0,
            classes: Vec::new(),
            mission_pack,
            intro: Intro::Absent,
            plaque: None,
            intermission: None,
            particles: Hexen2Particles::default(),
            screen_error: None,
            deltas: Deltas::default(),
            effects: Effects::default(),
            bar: Bar::default(),
            inventory: Inventory::default(),
        }
    }

    /// `CL_ClearState`'s wipe of `cl`, the effects and the streams: everything but
    /// `sv_kingofhill`, which is not `cl`'s. `cl_protocol` is not `cl`'s either, but the
    /// serverinfo that clears sets it next.
    fn cleared(&self) -> Self {
        let mut particles = self.particles.clone();
        particles.clear();
        Self {
            king_of_hill: self.king_of_hill,
            particles,
            bar: self.bar.cleared(),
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
        find(&SC1_FIELDS, &self.inventory.sc1).or_else(|| find(&SC2_FIELDS, &self.inventory.sc2))
    }

    /// `cl.puzzle_pieces`: each piece's name, at most 9 bytes.
    #[must_use]
    pub const fn puzzle_pieces(&self) -> &[Vec<u8>; PUZZLE_PIECES] {
        &self.inventory.puzzle_pieces
    }

    /// `cl.info_mask` and `cl.info_mask2`.
    #[must_use]
    pub const fn info_masks(&self) -> [u32; 2] {
        self.inventory.info_masks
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
        self.effects.slots.get(n).copied()
    }

    /// The streams.
    #[must_use]
    pub const fn streams(&self) -> &[Stream; MAX_STREAMS] {
        &self.effects.streams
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
}
