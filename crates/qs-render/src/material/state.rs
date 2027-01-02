// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, BE_SendPassBlendDepthMask
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, Shader_PolygonOffset

//! How the GPU mixes a pass of a material with what is there (FTEMAT-8).

use qc_vm::convert::float_to_int;

use super::{AlphaTest, Blend, Channels, DepthTest, DepthWrite, Hidden, Material, Pass};
use crate::gpu::EntityPass;
use qs_client::Mixing;

/// How the GPU draws a pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PassState {
    /// `None` when it takes the place of what is there.
    pub(crate) blend: Option<Blend>,
    pub(crate) test: AlphaTest,
    pub(crate) depth: DepthTest,
    pub(crate) write: DepthWrite,
    pub(crate) channels: Channels,
    pub(crate) hidden: Hidden,
    pub(crate) nearer: Nearer,
}

/// `polyoffset_t`: how much nearer than its place something is drawn, so that what it lies on does
/// not hide it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Nearer {
    #[default]
    NotAtAll,
    /// By this many of the smallest steps of depth, and more where it is steep.
    By(i32),
}

impl Nearer {
    /// `Shader_PolygonOffset`: what `polygonoffset` asks for.
    fn of(offset: Option<f32>) -> Self {
        const STEPS: f32 = 25.0;
        offset.map_or(Self::NotAtAll, |by| Self::By(float_to_int(STEPS * by)))
    }

    /// How much is added to the depth.
    pub(crate) const fn steps(self) -> i32 {
        match self {
            Self::NotAtAll => 0,
            Self::By(steps) => steps.wrapping_neg(),
        }
    }

    pub(crate) const fn slope(self) -> f32 {
        const SLOPE: f32 = -0.05;
        match self {
            Self::NotAtAll => 0.0,
            Self::By(_) => SLOPE,
        }
    }
}

impl PassState {
    /// `BE_SendPassBlendDepthMask`: how `pass` of `material` is drawn on an entity of the pass
    /// `entity`. One that is seen through, `BEF_FORCETRANSPARENT`, blends what would take the
    /// place of what is there.
    pub(super) fn of(pass: &Pass, material: &Material, entity: EntityPass) -> Self {
        let state = Self {
            blend: pass.blend,
            test: pass.test,
            depth: pass.depth,
            write: pass.write,
            channels: pass.channels,
            hidden: material.hidden,
            nearer: Nearer::of(material.offset),
        };
        let replaces = matches!(state.blend, None | Some(Blend::OPAQUE));
        match entity {
            EntityPass::Alpha if replaces || state.test == AlphaTest::From128 => Self {
                blend: Some(Blend::ALPHA),
                test: AlphaTest::Above0,
                ..state
            },
            EntityPass::Alpha | EntityPass::Opaque => state,
        }
    }

    /// The same on an entity that is mixed with what is behind it as `mixing` says (FTENET-10.1).
    pub(crate) fn mixed(self, mixing: Mixing) -> Self {
        match mixing {
            Mixing::Over | Mixing::Through => self,
            Mixing::Added => Self {
                blend: Some(Blend::ADDED),
                test: AlphaTest::All,
                write: DepthWrite::Leaves,
                ..self
            },
        }
    }
}
