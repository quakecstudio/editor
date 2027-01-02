// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_main.c, CL_AllocDlight, CL_DecayLights
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_main.c, CL_AllocDlight

//! The dynamic lights (CLIENT-5.7).

use qs_units::Vec3;

use super::clock::Clock;
use crate::scene::{LightKind, WHITE_LIGHT};

/// A dynamic light, `dlight_t` (CLIENT-5.7).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct DLight {
    pub(super) origin: Vec3,
    pub(super) radius: f32,
    pub(super) die: f32,
    pub(super) decay: f32,
    pub(super) minlight: f32,
    pub(super) key: i32,
    pub(super) color: [f32; 3],
    /// How much of each colour it loses in a second, as FTE's lights do (FTENET-11.4).
    pub(super) fade: [f32; 3],
    pub(super) kind: LightKind,
}

/// `cl_dlights`.
#[derive(Clone, Debug)]
pub(super) struct Lights {
    pub(super) slots: Vec<DLight>,
    /// Where an impossible index would land, never read.
    spare: DLight,
}

impl Lights {
    /// `limit` lights, none lit.
    pub(super) fn new(limit: usize) -> Self {
        Self {
            slots: vec![DLight::default(); limit.max(1)],
            spare: DLight::default(),
        }
    }

    /// `CL_AllocDlight (key)` at `time`: the light of the same key, else one that has died, else
    /// the first.
    pub(super) fn alloc(&mut self, key: i32, time: f32) -> &mut DLight {
        let index = if key != 0 {
            self.slots.iter().position(|dl| dl.key == key)
        } else {
            None
        };
        let index = index
            .or_else(|| self.slots.iter().position(|dl| dl.die < time))
            .unwrap_or(0)
            .min(self.slots.len().saturating_sub(1));
        // The index is within the array; the fallback never runs.
        let dl = self.slots.get_mut(index).unwrap_or(&mut self.spare);
        *dl = DLight {
            key,
            color: WHITE_LIGHT,
            ..DLight::default()
        };
        dl
    }

    /// `CL_DecayLights`.
    pub(super) fn decay(&mut self, clock: &Clock) {
        let time = clock.time - clock.old_time;
        for dl in &mut self.slots {
            if dl.die < clock.time || dl.radius == 0.0 {
                continue;
            }
            dl.radius = (dl.radius - time * dl.decay).max(0.0);
            for (part, fade) in dl.color.iter_mut().zip(dl.fade) {
                if fade != 0.0 {
                    *part = (*part - time * fade).max(0.0);
                }
            }
        }
    }
}
