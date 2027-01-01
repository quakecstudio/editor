// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/q1bsp.c, Q1BSP_TranslateContents
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/world.c, World_ClipMoveToEntity, World_ContentsOfLinks, World_Move
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, FTEToDPContents
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_pointcontents

//! What fills a place in FTE's world: a set of bits, where a Quake map has one number
//! (FTEBI-21.1).

use core::ops::{BitOr, BitOrAssign};

/// `FTECONTENTS_*`: what fills a place, or what a move stops at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Contents(u32);

impl Contents {
    pub(crate) const EMPTY: Self = Self(0);
    pub(crate) const SOLID: Self = Self(0x0000_0001);
    pub(crate) const WINDOW: Self = Self(0x0000_0002);
    pub(crate) const LAVA: Self = Self(0x0000_0008);
    pub(crate) const SLIME: Self = Self(0x0000_0010);
    pub(crate) const WATER: Self = Self(0x0000_0020);
    pub(crate) const LADDER: Self = Self(0x0000_4000);
    pub(crate) const PLAYER_CLIP: Self = Self(0x0001_0000);
    pub(crate) const MONSTER_CLIP: Self = Self(0x0002_0000);
    /// The first of `Q2CONTENTS_CURRENT_0` to `Q2CONTENTS_CURRENT_DOWN`, a bit each.
    const FIRST_CURRENT: u32 = 0x0004_0000;
    pub(crate) const BODY: Self = Self(0x0200_0000);
    pub(crate) const CORPSE: Self = Self(0x0400_0000);
    pub(crate) const SKY: Self = Self(0x8000_0000);
    /// `Q3CONTENTS_DONOTENTER`.
    const DO_NOT_ENTER: Self = Self(0x0020_0000);
    /// `Q3CONTENTS_BOTCLIP`.
    const BOT_CLIP: Self = Self(0x0040_0000);
    /// Everything: a move that stops at whatever it meets.
    pub(crate) const ALL: Self = Self(u32::MAX);
    /// `FTECONTENTS_FLUID`: "sky is a fluid for q1 code".
    pub(crate) const FLUID: Self = Self(Self::WATER.0 | Self::SLIME.0 | Self::LAVA.0 | Self::SKY.0);
    /// `MASK_WORLDSOLID`.
    pub(crate) const WORLD_SOLID: Self = Self(Self::SOLID.0 | Self::WINDOW.0);
    /// `MASK_PLAYERSOLID`.
    pub(crate) const PLAYER_SOLID: Self =
        Self(Self::SOLID.0 | Self::PLAYER_CLIP.0 | Self::WINDOW.0 | Self::BODY.0);

    /// Each of `DPCONTENTS_SOLID` to `DPCONTENTS_BOTCLIP`, DarkPlaces' bits from the lowest.
    const DARKPLACES: [Self; 12] = [
        Self::SOLID,
        Self::WATER,
        Self::SLIME,
        Self::LAVA,
        Self::SKY,
        Self::BODY,
        Self::CORPSE,
        // `Q3CONTENTS_NODROP`, which is the sky's bit.
        Self::SKY,
        Self::PLAYER_CLIP,
        Self::MONSTER_CLIP,
        Self::DO_NOT_ENTER,
        Self::BOT_CLIP,
    ];

    /// The contents these bits are.
    pub(crate) const fn from_bits(bits: i32) -> Self {
        Self(bits.cast_unsigned())
    }

    /// The bits, as a program has them.
    pub(crate) const fn bits(self) -> i32 {
        self.0.cast_signed()
    }

    /// Whether the two have a bit in common.
    pub(crate) const fn meets(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// `Q2CONTENTS_CURRENT_0` and the five after it.
    fn current(number: u32) -> Self {
        Self(Self::FIRST_CURRENT.wrapping_shl(number))
    }

    /// `Q1BSP_TranslateContents`: what a leaf of a Quake map has.
    pub(crate) fn of_leaf(leaf: LeafContents) -> Self {
        match leaf {
            // The engine says that it does not know the number, and takes it as solid.
            LeafContents::Solid | LeafContents::Stripped | LeafContents::Unknown => Self::SOLID,
            LeafContents::Sky => Self::SKY | Self::PLAYER_CLIP | Self::MONSTER_CLIP,
            other => Self::forced(other),
        }
    }

    /// What a brush model is filled with when its `skin` is below 0.
    pub(crate) fn forced(skin: LeafContents) -> Self {
        match skin {
            LeafContents::Empty
            | LeafContents::Translucent
            | LeafContents::Stripped
            | LeafContents::Unknown => Self::EMPTY,
            LeafContents::Solid => Self::SOLID,
            LeafContents::Water => Self::WATER,
            LeafContents::Slime => Self::SLIME,
            LeafContents::Lava => Self::LAVA,
            LeafContents::Sky => Self::SKY,
            LeafContents::Clip => Self::PLAYER_CLIP | Self::MONSTER_CLIP,
            LeafContents::Current(number) => Self::WATER | Self::current(number),
            LeafContents::Ladder => Self::LADDER,
            LeafContents::MonsterClip => Self::MONSTER_CLIP,
            LeafContents::PlayerClip => Self::PLAYER_CLIP,
            LeafContents::Corpse => Self::CORPSE,
        }
    }

    /// `q1toftecontents`: what a move through a hull meets at the end of a branch, which is not
    /// all that the same leaf has for a point.
    pub(crate) fn of_branch(leaf: LeafContents) -> Self {
        match leaf {
            LeafContents::Stripped => Self::SOLID,
            LeafContents::Clip => Self::PLAYER_CLIP,
            LeafContents::Current(number) => Self::current(number),
            LeafContents::Translucent => Self::WINDOW,
            LeafContents::Unknown
            | LeafContents::MonsterClip
            | LeafContents::PlayerClip
            | LeafContents::Corpse => Self::EMPTY,
            other => Self::forced(other),
        }
    }

    /// The contents DarkPlaces' `bits` are.
    pub(crate) fn of_darkplaces(bits: i32) -> Self {
        let mut contents = Self::EMPTY;
        for (place, part) in Self::DARKPLACES.into_iter().enumerate() {
            if bits & (1 << place) != 0 {
                contents |= part;
            }
        }
        contents
    }

    /// `FTEToDPContents`: the bits DarkPlaces has for these.
    pub(crate) fn darkplaces(self) -> i32 {
        let places = Self::DARKPLACES.into_iter().enumerate();
        places
            .filter(|(_, part)| self.meets(*part))
            .fold(0, |bits, (place, _)| bits | (1 << place))
    }

    /// What a player in it swims in, by id's number (FTEBI-21.14).
    pub(crate) fn liquid(self) -> Option<i32> {
        let liquids = [
            (Self::LAVA, CONTENTS_LAVA),
            (Self::SLIME, CONTENTS_SLIME),
            (Self::WATER, CONTENTS_WATER),
            (Self::SKY, CONTENTS_SKY),
        ];
        let found = liquids.into_iter().find(|(part, _)| self.meets(*part));
        found.map(|(_, number)| number)
    }

    /// The one number a program of Quake's knows the contents by, as `PF_pointcontents` gives it.
    pub(crate) fn quake(self) -> i32 {
        let known = [
            (Self::SOLID, CONTENTS_SOLID),
            (Self::SKY, CONTENTS_SKY),
            (Self::LAVA, CONTENTS_LAVA),
            (Self::SLIME, CONTENTS_SLIME),
            (Self::WATER, CONTENTS_WATER),
            (Self::LADDER, CONTENTS_LADDER),
        ];
        known
            .into_iter()
            .find(|(part, _)| self.meets(*part))
            .map_or(CONTENTS_EMPTY, |(_, number)| number)
    }
}

impl BitOr for Contents {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Contents {
    fn bitor_assign(&mut self, other: Self) {
        *self = *self | other;
    }
}

const CONTENTS_EMPTY: i32 = -1;
const CONTENTS_SOLID: i32 = -2;
const CONTENTS_WATER: i32 = -3;
const CONTENTS_SLIME: i32 = -4;
const CONTENTS_LAVA: i32 = -5;
const CONTENTS_SKY: i32 = -6;
/// "STRIPPED", which the table of a move has and no other does.
const CONTENTS_STRIPPED: i32 = -7;
const CONTENTS_CLIP: i32 = -8;
const CONTENTS_CURRENT_0: i32 = -9;
const CONTENTS_CURRENT_DOWN: i32 = -14;
const CONTENTS_TRANS: i32 = -15;
const CONTENTS_LADDER: i32 = -16;
const CONTENTS_MONSTER_CLIP: i32 = -17;
const CONTENTS_PLAYER_CLIP: i32 = -18;
const CONTENTS_CORPSE: i32 = -19;

/// `q1contents_e`: the numbers a map's leaf or an entity's `skin` says its contents by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeafContents {
    Empty,
    Solid,
    Water,
    Slime,
    Lava,
    Sky,
    Stripped,
    Clip,
    /// `HLCONTENTS_CURRENT_0`, and the five after it.
    Current(u32),
    Translucent,
    Ladder,
    MonsterClip,
    PlayerClip,
    Corpse,
    Unknown,
}

impl From<i32> for LeafContents {
    fn from(number: i32) -> Self {
        match number {
            CONTENTS_EMPTY => Self::Empty,
            CONTENTS_SOLID => Self::Solid,
            CONTENTS_WATER => Self::Water,
            CONTENTS_SLIME => Self::Slime,
            CONTENTS_LAVA => Self::Lava,
            CONTENTS_SKY => Self::Sky,
            CONTENTS_STRIPPED => Self::Stripped,
            CONTENTS_CLIP => Self::Clip,
            CONTENTS_CURRENT_DOWN..=CONTENTS_CURRENT_0 => {
                Self::Current(CONTENTS_CURRENT_0.abs_diff(number))
            }
            CONTENTS_TRANS => Self::Translucent,
            CONTENTS_LADDER => Self::Ladder,
            CONTENTS_MONSTER_CLIP => Self::MonsterClip,
            CONTENTS_PLAYER_CLIP => Self::PlayerClip,
            CONTENTS_CORPSE => Self::Corpse,
            _ => Self::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Contents, LeafContents};

    /// What a leaf of this number has for a point, and what a move meets there.
    fn leaf(number: i32) -> [Contents; 2] {
        let leaf = LeafContents::from(number);
        [Contents::of_leaf(leaf), Contents::of_branch(leaf)]
    }

    // spec FTEBI-21.1: a leaf's number says what is in it, and a point and a move differ on some
    #[test]
    fn a_leafs_number_says_what_is_in_it() {
        let clipped_sky = Contents::SKY | Contents::PLAYER_CLIP | Contents::MONSTER_CLIP;
        assert_eq!(leaf(-1), [Contents::EMPTY; 2]);
        assert_eq!(leaf(-2), [Contents::SOLID; 2]);
        assert_eq!(leaf(-6), [clipped_sky, Contents::SKY]);
        assert_eq!(leaf(-7), [Contents::SOLID; 2]);
        assert_eq!(leaf(-15), [Contents::EMPTY, Contents::WINDOW]);
        assert_eq!(leaf(-20), [Contents::SOLID, Contents::EMPTY]);
        assert_ne!(clipped_sky, Contents::SKY);
    }

    // spec FTEBI-21.1: the sets that a move is asked about by one name
    #[test]
    fn a_set_has_each_of_its_parts() {
        let liquids = [
            Contents::WATER,
            Contents::SLIME,
            Contents::LAVA,
            Contents::SKY,
        ];
        assert!(liquids.iter().all(|part| Contents::FLUID.meets(*part)));
        let stops_a_player = [
            Contents::SOLID,
            Contents::PLAYER_CLIP,
            Contents::WINDOW,
            Contents::BODY,
        ];
        let stopped = |part: &Contents| Contents::PLAYER_SOLID.meets(*part);
        assert!(stops_a_player.iter().all(stopped));
        assert!(!stopped(&Contents::MONSTER_CLIP) && !Contents::FLUID.meets(Contents::SOLID));
    }
}
