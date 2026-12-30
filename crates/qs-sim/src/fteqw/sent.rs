// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_EncodeSize, COM_DecodeSize

//! The players and the other entities as the server last sent them, and where the client shows them
//! between two of the server's messages (CSM-29).

use std::rc::Rc;

use qc_edict::EdictNumber;
use qc_vm::convert::float_to_int;
use qs_units::{Bounds, Vec3};

/// The bytes of a tint that is as bright as the model itself.
const PLAIN_TINT: [u8; 3] = [32; 3];
/// `RENDER_COLORMAPPED`: the colormap is two rows of the palette and no player.
const HAS_ROWS: u8 = 32;
/// `SCALE_ORIGIN_ORIGIN`: an entity grows from its origin.
pub(super) const GROWS_FROM_ORIGIN: u8 = 0x60;

/// Where the top of a solid's box is counted from.
const LOWEST: f32 = 32768.0;

/// `solidsize`: what an entity is to the moves that a client predicts, as the server sends it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SolidSize(u32);

impl SolidSize {
    /// `ES_SOLID_NOT`: nothing runs into it.
    pub const NOT: Self = Self(0);
    /// `ES_SOLID_BSP`: it is as solid as its model.
    pub const MODEL: Self = Self(31);

    /// What the server's number `bits` says.
    #[must_use]
    pub const fn new(bits: u32) -> Self {
        Self(bits)
    }

    /// The server's number.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// `COM_EncodeSize`: the number for a box.
    pub(super) fn of(size: Bounds) -> Self {
        /// What a box of no size at all has, which nothing runs into.
        const POINT: u32 = 0x8000_0000;
        let byte = |low: f32| u8::try_from(float_to_int(-low).clamp(0, u8::MAX.into()));
        let top = float_to_int(size.maxs().z() + LOWEST).clamp(0, u16::MAX.into());
        let [up_low, up_high, ..] = top.to_le_bytes();
        let side = byte(size.mins().x()).unwrap_or(0);
        let down = byte(size.mins().z()).unwrap_or(0);
        match u32::from_le_bytes([side, down, up_low, up_high]) {
            POINT => Self::NOT,
            size => Self(size),
        }
    }

    /// `COM_DecodeSize`: the box that the number is for.
    #[must_use]
    pub fn bounds(self) -> Bounds {
        let [side, down, up_low, up_high] = self.0.to_le_bytes();
        let side = f32::from(side);
        let top = f32::from(u16::from_le_bytes([up_low, up_high])) - LOWEST;
        Bounds::new(
            Vec3::new(-side, -side, -f32::from(down)),
            Vec3::new(side, side, top),
        )
    }
}

/// One of an entity's two animations: the frame that it is at, and the one that it comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameChange {
    pub frame: u16,
    /// When the frame started, by the server's clock.
    pub since: f32,
    pub before: u16,
    pub before_since: f32,
    /// `framelerpdeltatime`: how long the change from the one to the other takes.
    pub lasts: f32,
}

/// `lerpents_t`: where the client shows an entity.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shifted {
    pub origin: Vec3,
    pub angles: [f32; 3],
    /// Where it is on its way to.
    pub next_origin: Vec3,
    pub next_angles: [f32; 3],
    pub frame: FrameChange,
    /// The animation of the bones before `base_bone`.
    pub base: FrameChange,
    pub base_bone: u8,
}

/// `entity_state_t`: an entity as the server last sent it.
#[derive(Clone, Debug, PartialEq)]
pub struct SentEntity {
    pub entity: EdictNumber,
    pub model: u16,
    pub second_model: u16,
    pub frame: u16,
    pub effects: u32,
    /// Where the server's last message has it.
    pub origin: Vec3,
    pub angles: [f32; 3],
    pub skin: u32,
    pub colormap: u16,
    /// `dpflags`: how it is drawn, `RENDER_*`.
    pub render_flags: u8,
    /// 16 is the size of the model.
    pub scale: u8,
    /// 16 is one unit.
    pub fatness: i8,
    /// Hexen II's `drawflags` and `abslight`.
    pub draw_flags: u8,
    pub own_light: u8,
    /// 32 is as the model is.
    pub tint: [u8; 3],
    pub glow: [u8; 3],
    /// 254 is all there, and 255 is for an entity that does not say.
    pub opacity: u8,
    pub glow_size: u8,
    pub glow_color: u8,
    /// Red, green, blue and the radius of the light that it gives. 1024 is a full colour.
    pub light: [u16; 4],
    pub light_style: u8,
    pub light_flags: u8,
    /// The entity that carries it, and the tag of that entity's model.
    pub tag_entity: u32,
    pub tag: u16,
    pub solid: SolidSize,
    /// The way that a player moves. 0x80 is for one on the ground, and 0x40 for one that holds the
    /// jump key.
    pub movetype: u8,
    /// What a player's keys ask for: forward, to the right and up.
    pub movement: [i16; 3],
    /// Where a player looks. 65536 is a whole turn.
    pub aim: [i16; 3],
    /// How long ago a player's place was true, in milliseconds.
    pub age: u8,
    /// 8 is one unit a second.
    pub velocity: [i16; 3],
    /// The pitch and the yaw of the way that it falls. 256 is a whole turn.
    pub gravity: [u8; 2],
    pub trail_effect: u16,
    /// The effect that it gives off all the time.
    pub steady_effect: u16,
    /// The animation of the bones before `base_bone`.
    pub base_frame: u16,
    pub base_bone: u8,
    /// The bones of a skeleton that the server moves.
    pub bones: Rc<[SentBone]>,
    pub shifted: Shifted,
}

/// A bone from its parent as the server sends it: its place, where 64 is one unit, and its turn.
pub type SentBone = [i16; 7];

impl SentEntity {
    /// What its `colormap` is.
    pub(super) const fn clothes(&self) -> ClothesUse {
        if self.render_flags & HAS_ROWS == 0 {
            ClothesUse::Player
        } else {
            ClothesUse::Rows
        }
    }
}

/// What an entity's `colormap` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ClothesUse {
    /// A player's number, up to the most players.
    #[default]
    Player,
    /// The row of the palette for the shirt times 16, and the one for the trousers.
    Rows,
}

impl Default for SentEntity {
    /// `nullentitystate`: an entity that the server has said nothing of.
    fn default() -> Self {
        const FULL_SIZE: u8 = 16;
        Self {
            entity: EdictNumber::WORLD,
            model: 0,
            second_model: 0,
            frame: 0,
            effects: 0,
            origin: Vec3::ZERO,
            angles: Default::default(),
            skin: 0,
            colormap: 0,
            render_flags: 0,
            scale: FULL_SIZE,
            fatness: 0,
            draw_flags: GROWS_FROM_ORIGIN,
            own_light: 0,
            tint: PLAIN_TINT,
            glow: PLAIN_TINT,
            opacity: u8::MAX,
            glow_size: 0,
            glow_color: 0,
            light: [0; _],
            light_style: 0,
            light_flags: 0,
            tag_entity: 0,
            tag: 0,
            solid: SolidSize::NOT,
            movetype: 0,
            movement: Default::default(),
            aim: Default::default(),
            age: 0,
            velocity: Default::default(),
            gravity: [0; 2],
            trail_effect: 0,
            steady_effect: 0,
            base_frame: 0,
            base_bone: 0,
            bones: Rc::default(),
            shifted: Shifted::default(),
        }
    }
}

/// `player_state_t`: a player as the server last sent it, in a game that sends players apart from
/// its other entities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SentPlayer {
    pub model: u16,
    /// `command.impulse`: the model of the weapon that the others see in its hands.
    pub weapon_model: u16,
    pub frame: u16,
    pub effects: u32,
    pub skin: i32,
    pub scale: f32,
    pub fatness: f32,
    /// 32 is as the model is.
    pub tint: [u8; 3],
    /// 254 is all there, and 255 is for a player that does not say.
    pub opacity: u8,
    pub size: Bounds,
    pub origin: Vec3,
    pub view_angles: [f32; 3],
    pub velocity: Vec3,
    /// The way that the player falls.
    pub gravity: Vec3,
    pub shifted: Shifted,
}

impl Default for SentPlayer {
    fn default() -> Self {
        Self {
            model: 0,
            weapon_model: 0,
            frame: 0,
            effects: 0,
            skin: 0,
            scale: 1.0,
            fatness: 0.0,
            tint: PLAIN_TINT,
            opacity: u8::MAX,
            size: Bounds::at(Vec3::ZERO),
            origin: Vec3::ZERO,
            view_angles: Default::default(),
            velocity: Vec3::ZERO,
            gravity: Vec3::ZERO,
            shifted: Shifted::default(),
        }
    }
}
