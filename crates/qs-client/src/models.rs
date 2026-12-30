// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_model.c, Mod_CalcAliasBounds, Mod_LoadSpriteModel

//! What the client needs to know of each model the server names (CLIENT-1.1): its kind, its
//! flags, whether its animation is synchronised or random (CLIENT-2.4) and, for an alias
//! model, each frame's poses and interval (CLIENT-7.3). The host reads the files; the client
//! asks it through [`Models`].

use std::rc::Rc;

use qc_vm::convert::int_to_float;

use qs_mdl::animated::AnimatedModel;
use qs_mdl::mdl::{Mdl, MdlFrameEntry};
use qs_mdl::spr::Sprite;
use qs_sim::client_program::{Event as ProgramEvent, Move, Packet};
use qs_sim::collision::LeafTree;
use qs_sim::fteqw_network::ProgramRead;
use qs_sim::reading::Reader;
use qs_units::{Axis, Bounds, Vec3};

use crate::client::Client;

/// `ST_RAND`: a model whose animation starts at a random time (CLIENT-2.4).
pub const SYNCTYPE_RAND: i32 = 1;

/// A model's `flags`, `EF_ROCKET` to `EF_TRACER3` (CLIENT-5.5).
pub mod flags {
    /// `EF_ROCKET`: a rocket trail and a light.
    pub const ROCKET: i32 = 1;
    /// `EF_GRENADE`: a smoke trail.
    pub const GRENADE: i32 = 2;
    /// `EF_GIB`: a blood trail.
    pub const GIB: i32 = 4;
    /// `EF_ROTATE`: the model turns, as a bonus item does.
    pub const ROTATE: i32 = 8;
    /// `EF_TRACER`: a green split trail.
    pub const TRACER: i32 = 16;
    /// `EF_ZOMGIB`: a small blood trail.
    pub const ZOMGIB: i32 = 32;
    /// `EF_TRACER2`: an orange split trail.
    pub const TRACER2: i32 = 64;
    /// `EF_TRACER3`: a purple trail.
    pub const TRACER3: i32 = 128;
}

/// One frame of an alias model: its first pose, how many poses it cycles through and the
/// interval between them (CLIENT-7.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameInfo {
    /// The frame's first pose.
    pub first_pose: usize,
    /// How many poses the frame has: 1 for a single frame.
    pub poses: usize,
    /// The seconds between a group's poses, 0 for a single frame.
    pub interval: f32,
}

/// What kind of model a precache entry is.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelKind {
    /// An `.mdl`: its frames for the animation lerp.
    Alias {
        /// Each frame's poses.
        frames: Vec<FrameInfo>,
    },
    /// A `.bsp`, the world or a brush model.
    Brush,
    /// A `.spr`: how many frame entries it has, `numframes`.
    Sprite {
        /// Its frame entries.
        frames: usize,
    },
    /// Any other model of a game that FTEQW runs: Quake's too, which show as FTEQW shows them.
    Animated(Rc<AnimatedModel>),
}

/// What the client knows of one model.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    /// Its kind.
    pub kind: ModelKind,
    /// Its `flags` (an alias model's `EF_` bits, else 0).
    pub flags: i32,
    /// Whether its animation starts at a random time, `ST_RAND`.
    pub random_sync: bool,
    /// Whether the animation lerp is off for it (`MOD_NOLERP`), as the FitzQuake lineage
    /// sets for a few models (CLIENT-7.3); never set by the files themselves.
    pub nolerp: bool,
    /// The CRC of its file, `CRC_Block`'s, which QuakeWorld's client sends the server for
    /// `progs/player.mdl` and `progs/eyes.mdl` (QW-14.2); 0 where the host does not read it.
    pub crc: u16,
    /// QuakeSpasm's `mod->mins` and `mod->maxs` for an alias model or a sprite, which a static
    /// entity's efrags are found from (VIEW-7.12); a brush model's are its BSP's, which the
    /// client takes from the world, so 0 here.
    pub bounds: Bounds,
}

impl ModelInfo {
    /// A brush model.
    #[must_use]
    pub const fn brush() -> Self {
        Self {
            kind: ModelKind::Brush,
            flags: 0,
            random_sync: false,
            nolerp: false,
            crc: 0,
            bounds: Bounds::at(Vec3::ZERO),
        }
    }

    /// An alias model's info from its file: the frames' poses and intervals, as
    /// `Mod_LoadAliasModel` keeps them (a group's interval is its last pose's).
    #[must_use]
    pub fn alias(mdl: &Mdl<'_>) -> Self {
        let mut frames = Vec::new();
        let mut first_pose = 0;
        for entry in &mdl.frames {
            let (poses, interval) = match entry {
                MdlFrameEntry::Single(_) => (1, 0.0),
                MdlFrameEntry::Group {
                    frames, intervals, ..
                } => (
                    frames.len().max(1),
                    // `Mod_LoadAliasGroup`: the group's first interval (REND-4.4).
                    intervals.first().copied().unwrap_or(0.0),
                ),
            };
            frames.push(FrameInfo {
                first_pose,
                poses,
                interval,
            });
            first_pose = first_pose.saturating_add(poses);
        }
        Self {
            kind: ModelKind::Alias { frames },
            flags: mdl.header.flags,
            random_sync: mdl.header.synctype == SYNCTYPE_RAND,
            nolerp: false,
            crc: 0,
            bounds: Self::alias_bounds(mdl),
        }
    }

    /// QuakeSpasm's `Mod_CalcAliasBounds`' `mins` and `maxs` (VIEW-7.12): each vertex of every
    /// pose, "`poseverts[i][j].v[k] * pheader->scale[k] + pheader->scale_origin[k]`", the box
    /// starting at "`FLT_MAX`" and "`-FLT_MAX`", so a model with no pose keeps them.
    fn alias_bounds(mdl: &Mdl<'_>) -> Bounds {
        let mut mins = Vec3::splat(f32::MAX);
        let mut maxs = Vec3::splat(-f32::MAX);
        let numverts = usize::try_from(mdl.header.numverts).unwrap_or(0);
        for entry in &mdl.frames {
            let poses = match entry {
                MdlFrameEntry::Single(frame) => core::slice::from_ref(frame),
                MdlFrameEntry::Group { frames, .. } => frames.as_slice(),
            };
            for pose in poses {
                for vertex in (0..numverts).filter_map(|j| pose.vertex(j)) {
                    let v = mdl.position(vertex);
                    for (axis, value) in Axis::ALL.into_iter().zip(v) {
                        // `q_min` and `q_max`: "`(a) < (b) ? (a) : (b)`" and its mirror.
                        if value < mins[axis] {
                            mins[axis] = value;
                        }
                        if value > maxs[axis] {
                            maxs[axis] = value;
                        }
                    }
                }
            }
        }
        Bounds::new(mins, maxs)
    }

    /// A model of a game that FTEQW runs, whose file has the checksum `crc`.
    #[must_use]
    pub fn animated(model: AnimatedModel, crc: u16) -> Self {
        let (flags, bounds) = match &model {
            AnimatedModel::Alias(model) => (model.flags.cast_signed(), model.bounds),
            // Half-Life's have no size of their own.
            AnimatedModel::HalfLife(_) => (0, Bounds::at(Vec3::ZERO)),
        };
        Self {
            kind: ModelKind::Animated(Rc::new(model)),
            flags,
            random_sync: false,
            nolerp: false,
            crc,
            bounds,
        }
    }

    /// A sprite's info from its file.
    #[must_use]
    pub fn sprite(sprite: &Sprite<'_>) -> Self {
        Self {
            kind: ModelKind::Sprite {
                frames: sprite.frames.len(),
            },
            flags: 0,
            random_sync: sprite.header.sync_type == SYNCTYPE_RAND,
            nolerp: false,
            crc: 0,
            bounds: Self::sprite_bounds(sprite),
        }
    }

    /// QuakeSpasm's `Mod_LoadSpriteModel`'s box (VIEW-7.12): "`mod->mins[0] = mod->mins[1] =
    /// -psprite->maxwidth/2;`", "`mod->mins[2] = -psprite->maxheight/2;`" and the positive
    /// halves for `maxs`, each an int divided toward zero before it is a float.
    fn sprite_bounds(sprite: &Sprite<'_>) -> Bounds {
        let half = |n: i32| {
            let low = int_to_float(n.wrapping_neg().checked_div(2).unwrap_or(0));
            let high = int_to_float(n.checked_div(2).unwrap_or(0));
            (low, high)
        };
        let (wide_low, wide_high) = half(sprite.header.width);
        let (tall_low, tall_high) = half(sprite.header.height);
        Bounds::new(
            Vec3::new(wide_low, wide_low, tall_low),
            Vec3::new(wide_high, wide_high, tall_high),
        )
    }

    /// Frame `frame`'s info for an alias model, frame 0 for one the model does not have
    /// (CLIENT-7.3); `None` for another kind.
    #[must_use]
    pub fn frame(&self, frame: usize) -> Option<FrameInfo> {
        match &self.kind {
            ModelKind::Alias { frames } => frames.get(frame).or_else(|| frames.first()).copied(),
            ModelKind::Brush | ModelKind::Sprite { .. } | ModelKind::Animated(_) => None,
        }
    }
}

/// Whether a client has a program of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramStart {
    Runs,
    Missing,
}

/// How the client learns of the models the server names (CLIENT-1.1): the host loads the
/// file and describes it, or says it is missing.
pub trait Models {
    /// The model named `name` (`progs/soldier.mdl`, `maps/e1m1.bsp`, `*3`), or `None` when
    /// it cannot be loaded, which stops the connection.
    fn describe(&mut self, name: &str) -> Option<ModelInfo>;

    /// The file `name` of the game's search path, `COM_LoadTempFile`, or `None` when it is not
    /// on it: what a QuakeWorld client reads to know a file is there before it downloads one
    /// (QW-24.2), and its players' skins (QW-25.3).
    fn load(&mut self, name: &str) -> Option<Vec<u8>>;

    /// The leaves of the map `world` (`maps/demo1.bsp`), which a Hexen II client asks for as it
    /// reads the serverinfo (H2-19.6). `None`, which every point is solid in, for a map that
    /// cannot be read, and here for a host that has no maps.
    fn leafs(&mut self, _world: &str) -> Option<LeafTree> {
        None
    }

    /// Starts the client's program, now that `client` knows the names of the level's models and
    /// sounds (FTENET-14.7).
    fn start_program(&mut self, _client: &Client) -> ProgramStart {
        ProgramStart::Missing
    }

    /// Has the client's program read the part of a message that FTEQW's server left to it
    /// (FTENET-7.8). There is none for a host that runs no such programs.
    fn program_reads(
        &mut self,
        _client: &Client,
        _message: &mut Reader<'_>,
        _packet: Packet,
    ) -> ProgramRead {
        ProgramRead::NoProgram
    }

    /// `CSQC_Input_Frame`: what the player asks for once the client's program has seen `asked`, the
    /// move that `client` is about to send (FTENET-14.8).
    fn program_moves(&mut self, _client: &Client, asked: Move) -> Move {
        asked
    }

    /// Tells the client's program of something that the server says: whether the program has seen
    /// to it, so that the client does not (FTENET-14.1).
    fn program_takes(&mut self, _client: &Client, _event: ProgramEvent<'_>) -> bool {
        false
    }
}

/// `RAND_MAX` of the C library whose `rand ()` the client's [`Random`] stands for, glibc's,
/// which `rand() * (1.0 / RAND_MAX)` divides by (H2-19.3).
pub const CLIENT_RAND_MAX: i32 = 0x7fff_ffff;

/// A source of `rand ()` for the client: the sync base, the lights' radii, the particle
/// effects and the beams' rolls.
pub trait Random {
    /// The next value, as C's `rand ()`: non-negative, at most `RAND_MAX`.
    fn rand(&mut self) -> i32;
}
