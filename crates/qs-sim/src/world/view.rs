// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors

//! What a host reads of a running world to draw and play it without decoding the server's
//! messages: the entities that have a model, a player's eye, the light styles and the sounds.

use qc_edict::EdictNumber;
use qc_types::Slot;
use qs_units::Vec3;

use super::World;
use crate::clients::ClientId;
use crate::physics::Sound;

/// What an entity in use shows: its model and where and how it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// The edict's number.
    pub number: EdictNumber,
    /// The model `modelindex` names in the model list, `maps/<map>.bsp`, `*n` for a brush
    /// submodel, or a file such as `progs/soldier.mdl`.
    pub model: String,
    /// `origin`.
    pub origin: Vec3,
    /// `angles`: pitch, yaw and roll in degrees.
    pub angles: [f32; 3],
    /// `frame`.
    pub frame: f32,
    /// `skin`.
    pub skin: f32,
}

impl World {
    /// The view angles the server told client `id` to take since the last call,
    /// `svc_setangle` as the client reads it (PHYS-10.2, NET-4.3).
    pub fn take_set_angle(&mut self, id: ClientId) -> Option<[f32; 3]> {
        self.server
            .clients
            .get_mut(id)
            .and_then(|slot| slot.set_angle.take())
    }

    /// Client `id`'s eye: its edict's `origin + view_ofs`, and its `v_angle`; `None` before it
    /// has entered the game.
    #[must_use]
    pub fn player_view(&self, id: ClientId) -> Option<(Vec3, [f32; 3])> {
        if !self.is_spawned(id) {
            return None;
        }
        let edicts = self.machine.edicts();
        let vector = |name: &str| {
            let Some(first) = self.field_slot(name) else {
                return Vec3::ZERO.get();
            };
            [0, 1, 2].map(|i| {
                edicts
                    .field(EdictNumber::new(id.edict()), first.saturating_add(i))
                    .map_or(0.0, Slot::as_f32)
            })
        };
        let eye = Vec3::from(vector("origin")) + Vec3::from(vector("view_ofs"));
        Some((eye, vector("v_angle")))
    }

    /// The string the progs last set for light style `style` with `lightstyle`, if any
    /// (BUILTIN-12.6), which the renderer animates (REND-5).
    #[must_use]
    pub fn light_style(&self, style: usize) -> Option<&str> {
        self.server
            .builtins
            .engine()
            .lightstyles
            .get(style)
            .and_then(Option::as_deref)
    }

    /// The names precached in list `kind`, entry 0 not counted: for models, the world and its
    /// submodels among them (LIMIT-6.2).
    #[must_use]
    pub fn precached(&self, kind: qc_builtins::Precache) -> usize {
        let engine = self.server.builtins.engine();
        let list = match kind {
            qc_builtins::Precache::Model => &engine.model_precache,
            qc_builtins::Precache::Sound => &engine.sound_precache,
        };
        list.len().saturating_sub(1)
    }

    /// One more than the highest light style the program has set with `lightstyle`, 0 for
    /// none (BUILTIN-12.6).
    #[must_use]
    pub fn light_styles_highest(&self) -> usize {
        self.server
            .builtins
            .engine()
            .lightstyles
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |style| style.saturating_add(1))
    }

    /// The light styles the program has set with `lightstyle` (BUILTIN-12.6).
    #[must_use]
    pub fn light_styles_set(&self) -> usize {
        self.server
            .builtins
            .engine()
            .lightstyles
            .iter()
            .filter(|style| style.is_some())
            .count()
    }

    /// The sounds the server has started since the last call, oldest first.
    pub fn take_sounds(&mut self) -> Vec<Sound> {
        core::mem::take(&mut self.server.sounds)
    }

    /// Every entity in use that has a model, the world first.
    #[must_use]
    pub fn entities(&self) -> Vec<Entity> {
        let edicts = self.machine.edicts();
        let float = |n: usize, field: &str| {
            self.field_slot(field)
                .and_then(|slot| edicts.field(EdictNumber::new(n), slot))
                .map_or(0.0, Slot::as_f32)
        };
        let vector = |n: usize, field: &str| {
            let Some(first) = self.field_slot(field) else {
                return Vec3::ZERO.get();
            };
            [0, 1, 2].map(|i| {
                edicts
                    .field(EdictNumber::new(n), first.saturating_add(i))
                    .map_or(0.0, Slot::as_f32)
            })
        };
        let precache = &self.server.builtins.engine().model_precache;
        (0..edicts.num_edicts())
            .filter(|&n| edicts.is_free(EdictNumber::new(n)) == Some(false))
            .filter_map(|n| {
                let index = whole(float(n, "modelindex"))?;
                let model = precache.get(index).filter(|m| !m.is_empty())?.clone();
                Some(Entity {
                    number: EdictNumber::new(n),
                    model,
                    origin: Vec3::from(vector(n, "origin")),
                    angles: vector(n, "angles"),
                    frame: float(n, "frame"),
                    skin: float(n, "skin"),
                })
            })
            .collect()
    }
}

/// `value` as an index when it is a whole number at least 0.
pub(super) fn whole(value: f32) -> Option<usize> {
    let small = (0..=u16::MAX).find(|&n| f32::from(n).to_bits() == value.to_bits())?;
    Some(usize::from(small))
}
