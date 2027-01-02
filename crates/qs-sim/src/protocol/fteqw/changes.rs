// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/protocol.h, UF_FRAME, UFP_FORWARD

//! Which parts of an entity a message has (FTENET-1.2).

use core::ops::{BitOr, BitOrAssign};

/// `UF_*`: which parts of an entity a message has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes(u64);

impl Changes {
    pub const FRAME: Self = Self(1);
    pub const ORIGIN_XY: Self = Self(1 << 1);
    pub const ORIGIN_Z: Self = Self(1 << 2);
    pub const ANGLES_XZ: Self = Self(1 << 3);
    pub const ANGLES_Y: Self = Self(1 << 4);
    pub const EFFECTS: Self = Self(1 << 5);
    pub const MOTION: Self = Self(1 << 6);
    pub const EXTENDED: Self = Self(1 << 7);
    pub const RESET: Self = Self(1 << 8);
    /// The frame, the skin and the models are shorts.
    pub const WIDE: Self = Self(1 << 9);
    pub const MODEL: Self = Self(1 << 10);
    pub const SKIN: Self = Self(1 << 11);
    pub const COLORMAP: Self = Self(1 << 12);
    pub const SOLID: Self = Self(1 << 13);
    pub const RENDER_FLAGS: Self = Self(1 << 14);
    pub const EXTENDED_2: Self = Self(1 << 15);
    pub const ALPHA: Self = Self(1 << 16);
    pub const SCALE: Self = Self(1 << 17);
    pub const BONES: Self = Self(1 << 18);
    pub const DRAW_FLAGS: Self = Self(1 << 19);
    pub const TAG: Self = Self(1 << 20);
    pub const LIGHT: Self = Self(1 << 21);
    pub const TRAIL: Self = Self(1 << 22);
    pub const EXTENDED_3: Self = Self(1 << 23);
    pub const TINT: Self = Self(1 << 24);
    pub const GLOW: Self = Self(1 << 25);
    pub const FATNESS: Self = Self(1 << 26);
    pub const SECOND_MODEL: Self = Self(1 << 27);
    pub const GRAVITY: Self = Self(1 << 28);
    /// The effects are a short, or a long when `EFFECTS` is there too.
    pub const WIDE_EFFECTS: Self = Self(1 << 29);
    pub const UNUSED: Self = Self(1 << 30 | 1 << 31);
    /// Only the server's: the way that the player moves is another.
    pub const MOVETYPE: Self = Self(1 << 32);
    /// Only the server's: where the player looks is sent as it is.
    pub const AIM: Self = Self(1 << 33);

    /// The bytes after the first: the part that says that each is there, and where it starts.
    pub const MORE: [(Self, u32); 3] = [
        (Self::EXTENDED, 8),
        (Self::EXTENDED_2, 16),
        (Self::EXTENDED_3, 24),
    ];

    /// Whether one of `parts` is there.
    #[must_use]
    pub const fn has(self, parts: Self) -> bool {
        self.0 & parts.0 != 0
    }

    #[must_use]
    pub const fn without(self, parts: Self) -> Self {
        Self(self.0 & !parts.0)
    }

    /// The parts of `list` whose value is another than it was.
    #[must_use]
    pub fn of(list: &[(bool, Self)]) -> Self {
        let changed = list.iter().filter(|(is_changed, _)| *is_changed);
        changed.fold(Self::default(), |all, (_, part)| all | *part)
    }

    /// The byte that starts at bit `shift`.
    #[must_use]
    pub fn byte(self, shift: u32) -> u8 {
        let [byte, ..] = (self.0 >> shift).to_le_bytes();
        byte
    }

    /// These and the parts of `byte`, which starts at bit `shift`.
    #[must_use]
    pub fn with_byte(self, shift: u32, byte: u8) -> Self {
        Self(self.0 | u64::from(byte) << shift)
    }

    /// The bits of parts that FTE gives no meaning.
    #[must_use]
    pub fn unknown(self) -> u32 {
        u32::try_from(self.0 & Self::UNUSED.0).unwrap_or(0)
    }
}

/// Whether an entity is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    No,
    Yes,
}

impl BitOr for Changes {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Changes {
    fn bitor_assign(&mut self, other: Self) {
        *self = *self | other;
    }
}

/// `UFP_*`: which parts of a player's movement a message has.
pub mod motion {
    pub const FORWARD: u8 = 1;
    pub const SIDE: u8 = 1 << 1;
    pub const UP: u8 = 1 << 2;
    pub const MOVETYPE: u8 = 1 << 3;
    pub const VELOCITY_XY: u8 = 1 << 4;
    pub const VELOCITY_Z: u8 = 1 << 5;
    pub const AGE: u8 = 1 << 6;
    pub const AIM: u8 = 1 << 7;
}

/// The bit of an entity's number that says that the entity is gone.
pub const ENTITY_GONE: i32 = 0x8000;
/// How many low bits of the number the first two bytes have. Without more the third byte is left
/// out, and the bit above these says whether it is there.
pub const ENTITY_LOW_BITS: u32 = 14;
/// `MLS_MASK` and `MLS_ADDLIGHT`: the light of Hexen II's flags, of which the last two have
/// `abslight` with them.
pub const LIGHT_KIND: u8 = 7;
pub const ADDS_LIGHT: u8 = 6;
/// The bits of an effect's number, and the one that says that another follows.
pub const EFFECT_BITS: u16 = 0x3fff;
pub const TWO_EFFECTS: u16 = 0x8000;
/// What a bone's data has: the bones, and the animation of the lower ones.
pub const HAS_BONES: u8 = 0x80;
pub const HAS_BASE: u8 = 0x40;
/// How the size of a solid is sent that [`SolidSize::of_code`] has no code for: in 16 bits, or in
/// 32.
pub const SIZE_SHORT: u8 = 16;
pub const SIZE_LONG: u8 = 32;
