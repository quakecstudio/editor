// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_EncodeSize, COM_DecodeSize, MSG_ReadSize16, MSG_WriteSize16
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/protocol.h, ES_SOLID_NOT, ES_SOLID_BSP, ES_SOLID_HULL1, ES_SOLID_HULL2, RENDER_COLORMAPPED

//! An entity as FTE's server tells a client of it (FTENET-3).

use std::rc::Rc;

use qc_edict::EdictNumber;
use qc_vm::convert::float_to_int;
use qs_units::{Bounds, Vec3};

/// The bytes of a tint that is as bright as the model itself.
const PLAIN_TINT: [u8; 3] = [32; 3];
/// `RENDER_COLORMAPPED`: the colormap is two rows of the palette and no player.
const HAS_ROWS: u8 = 32;
/// `SCALE_ORIGIN_ORIGIN`: an entity grows from its origin.
pub const GROWS_FROM_ORIGIN: u8 = 0x60;

/// `ES_SOLID_HULL1` and `ES_SOLID_HULL2`: the two boxes that id's maps have hulls for.
const PLAYER_BOX: SolidSize = SolidSize(0x8020_1810);
const LARGE_BOX: SolidSize = SolidSize(0x8040_1820);
/// Where the height of the top is in a size.
const TOP_AT: u32 = 16;
/// The height that the top is counted from.
const LOWEST: u16 = 32768;
/// A size of 16 bits counts in eighths, and its top from 32 below.
const EIGHTH: u32 = 8;
const SHORT_LOWEST: u32 = 32768 - 32;
const SHORT_SIDE: u32 = 0x1f;
const SHORT_TOP: u32 = 0x3f;
const SHORT_DOWN_AT: u32 = 5;
const SHORT_TOP_AT: u32 = 10;
/// The sizes that are sent as a byte alone.
const SIZES: [(SolidSize, u8); 4] = [
    (SolidSize::NOT, 0),
    (SolidSize::MODEL, 1),
    (PLAYER_BOX, 2),
    (LARGE_BOX, 3),
];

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
    #[must_use]
    pub fn of(size: Bounds) -> Self {
        /// What a box of no size at all has, which nothing runs into.
        const POINT: u32 = 0x8000_0000;
        let byte = |low: f32| u8::try_from(float_to_int(-low).clamp(0, u8::MAX.into()));
        let top = float_to_int(size.maxs().z() + f32::from(LOWEST)).clamp(0, u16::MAX.into());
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
        let top = f32::from(u16::from_le_bytes([up_low, up_high])) - f32::from(LOWEST);
        Bounds::new(
            Vec3::new(-side, -side, -f32::from(down)),
            Vec3::new(side, side, top),
        )
    }

    /// The byte that a size of the usual ones is sent as.
    pub(crate) fn code(self) -> Option<u8> {
        let known = SIZES.into_iter().find(|(size, _)| *size == self);
        known.map(|(_, code)| code)
    }

    /// The usual size that is sent as `code`.
    #[must_use]
    pub fn of_code(code: u8) -> Option<Self> {
        let known = SIZES.into_iter().find(|(_, known)| *known == code);
        known.map(|(size, _)| size)
    }

    /// The size as `MSG_WriteSize16` packs it, when nothing of it is lost.
    pub(crate) fn short(self) -> Option<u16> {
        let [side, down, ..] = self.bits().to_le_bytes();
        let side = u32::from(side).wrapping_div(EIGHTH);
        let down = u32::from(down).wrapping_div(EIGHTH);
        let top = (self.bits() >> TOP_AT).wrapping_sub(SHORT_LOWEST);
        let top = top.wrapping_div(EIGHTH) & SHORT_TOP;
        let short = u16::try_from(side | down << SHORT_DOWN_AT | top << SHORT_TOP_AT).ok()?;
        (Self::of_short(short) == self).then_some(short)
    }

    /// `MSG_ReadSize16`.
    #[must_use]
    pub fn of_short(short: u16) -> Self {
        let short = u32::from(short);
        if short == Self::MODEL.bits() {
            return Self::MODEL;
        }
        let part = |at: u32, bits: u32| (short >> at & bits).wrapping_mul(EIGHTH);
        let top = part(SHORT_TOP_AT, SHORT_TOP).wrapping_add(SHORT_LOWEST);
        Self::new(part(0, SHORT_SIDE) | part(SHORT_DOWN_AT, SHORT_SIDE) << u8::BITS | top << TOP_AT)
    }
}

/// `entity_state_t`: an entity as the server last sent it.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityState {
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
    pub bones: Rc<[BoneState]>,
}

/// A bone from its parent as the server sends it: its place, where 64 is one unit, and its turn.
pub type BoneState = [i16; 7];

impl EntityState {
    /// What its `colormap` is.
    #[must_use]
    pub const fn clothes(&self) -> ClothesUse {
        if self.render_flags & HAS_ROWS == 0 {
            ClothesUse::Player
        } else {
            ClothesUse::Rows
        }
    }
}

/// What an entity's `colormap` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClothesUse {
    /// A player's number, up to the most players.
    #[default]
    Player,
    /// The row of the palette for the shirt times 16, and the one for the trousers.
    Rows,
}

impl Default for EntityState {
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
        }
    }
}
