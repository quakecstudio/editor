// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_LinkViewModel
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/view.c, V_CalcGunPositionAngle, V_CalcBob

//! The weapon in the player's hand, as FTEQW draws it (FTENET-15).

use std::rc::Rc;

use qc_builtins::engine_state::Cvars;
use qc_edict::EdictNumber;
use qs_mdl::animated::{Blend, FrameState};
use qs_sim::client_program::{DrawnAs, DrawnEntity, Shader, Shown};
use qs_sim::fteqw_network::Leaning;
use qs_units::Vec3;

use crate::client::player::stat;
use crate::client::scene::IT_INVISIBILITY;
use crate::client::{Client, ModelIndex};
use crate::scene::Sway;
use crate::view::{Footing, Refdef};

/// The settings that the weapon is drawn by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GunSettings {
    /// `r_drawviewmodel` and `r_drawviewmodelinvis`: how much of it is seen, and how much while the
    /// player is invisible.
    pub alpha: f32,
    pub unseen_alpha: f32,
    /// `cl_gunx`, `cl_guny` and `cl_gunz`: how far it is moved to the right, down and forward.
    pub right: f32,
    pub down: f32,
    pub forward: f32,
    /// `cl_gunanglex`, `cl_gunangley` and `cl_gunanglez`.
    pub angles: [f32; 3],
    /// `cl_bobmodel`, `cl_bobmodel_side`, `cl_bobmodel_up` and `cl_bobmodel_speed`: the way it
    /// swings while the player walks. 0 for the first is for a weapon that does not.
    pub swings: f32,
    pub swing_side: f32,
    pub swing_up: f32,
    pub swing_speed: f32,
    /// `r_viewmodel_quake`: anything but 0 lifts it over the status bar, as id's client does.
    pub lifts: f32,
}

impl Default for GunSettings {
    fn default() -> Self {
        const SIDE: f32 = 0.15;
        const UP: f32 = 0.06;
        const SPEED: f32 = 7.0;
        Self {
            alpha: 1.0,
            unseen_alpha: 0.0,
            right: 0.0,
            down: 0.0,
            forward: 0.0,
            angles: <[f32; 3]>::default(),
            swings: 0.0,
            swing_side: SIDE,
            swing_up: UP,
            swing_speed: SPEED,
            lifts: 0.0,
        }
    }
}

impl GunSettings {
    /// The settings that `cvars` has, each of them as FTEQW starts with it when it is not there.
    #[must_use]
    pub fn of(cvars: &Cvars) -> Self {
        let otherwise = Self::default();
        let value = |name: &str, otherwise: f32| cvars.value(name).unwrap_or(otherwise);
        Self {
            alpha: value("r_drawviewmodel", otherwise.alpha),
            unseen_alpha: value("r_drawviewmodelinvis", otherwise.unseen_alpha),
            right: value("cl_gunx", 0.0),
            down: value("cl_guny", 0.0),
            forward: value("cl_gunz", 0.0),
            angles: ["cl_gunanglex", "cl_gunangley", "cl_gunanglez"].map(|name| value(name, 0.0)),
            swings: value("cl_bobmodel", otherwise.swings),
            swing_side: value("cl_bobmodel_side", otherwise.swing_side),
            swing_up: value("cl_bobmodel_up", otherwise.swing_up),
            swing_speed: value("cl_bobmodel_speed", otherwise.swing_speed),
            lifts: value("r_viewmodel_quake", otherwise.lifts),
        }
    }
}

/// `pv->vm`: what the weapon has shown until now.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HeldWeapon {
    model: i32,
    frame: i32,
    frame_before: i32,
    /// When each of the two started.
    since: f32,
    since_before: f32,
    /// How long the one takes to become the other.
    lasts: f32,
    /// `bobtime` and `bobcltime`: how long the player has walked, and until when that was counted.
    walked: f32,
    walked_until: f32,
}

impl HeldWeapon {
    /// The weapon shows `frame` of `model` at `time`.
    fn change(&mut self, model: i32, frame: i32, time: f32) {
        const AT_FIRST: f32 = 0.1;
        const SHORTEST: f32 = 0.01;
        const LONGEST: f32 = 0.2;
        if self.model != model {
            *self = Self {
                model,
                frame,
                frame_before: frame,
                since: time,
                since_before: time,
                lasts: AT_FIRST,
                ..*self
            };
        } else if self.frame != frame {
            self.frame_before = self.frame;
            self.frame = frame;
            self.since_before = self.since;
            self.lasts = (time - self.since).clamp(SHORTEST, LONGEST);
            self.since = time;
        }
    }

    fn shown(&self, time: f32) -> FrameState<'static> {
        let share = ((time - self.since) / self.lasts).clamp(0.0, 1.0);
        let blend = |animation, since, weight| Blend {
            animation,
            time: time - since,
            weight,
        };
        let mut state = FrameState::default();
        let [now, before, ..] = &mut state.regular.blends;
        *now = blend(self.frame, self.since, share);
        *before = blend(self.frame_before, self.since_before, 1.0 - share);
        state
    }
}

impl Client {
    /// The weapon of `refdef` as it is drawn, from the hand, and how it swings. Nothing for a client
    /// that does not read FTEQW's server.
    pub(in crate::client) fn link_weapon(&mut self, refdef: &Refdef) -> (Vec<DrawnEntity>, Sway) {
        let Some(mut fteqw) = self.fteqw.take() else {
            return (Vec::new(), Sway::default());
        };
        let sway = self.sway(&mut fteqw.weapon, fteqw.settings.guns);
        let weapon = refdef.weapon.model;
        let is_shown = weapon != ModelIndex::NONE
            && self.player.stats[stat::HEALTH] > 0
            && !self.state.watches_without_weapon();
        let linked = if is_shown {
            self.linked_weapon(&mut fteqw, weapon)
        } else {
            Vec::new()
        };
        self.fteqw = Some(fteqw);
        (linked, sway)
    }

    fn linked_weapon(&self, fteqw: &mut super::Fteqw, weapon: ModelIndex) -> Vec<DrawnEntity> {
        /// `DRF_TRANSLUCENT` and `DPEF_NOGUNBOB`.
        const TRANSLUCENT: u8 = 128;
        const STEADY: u32 = 1 << 8;
        let settings = fteqw.settings.guns;
        if settings.alpha <= 0.0 {
            return Vec::new();
        }
        let mut alpha = settings.alpha.min(1.0);
        if self.player.items & IT_INVISIBILITY != 0 {
            alpha *= settings.unseen_alpha.min(1.0);
        }
        let number = i32::try_from(weapon.get()).unwrap_or(0);
        let Some(name) = self.level.model_names.get(weapon.get()) else {
            fteqw.weapon.model = 0;
            return Vec::new();
        };
        if alpha <= 0.0 {
            return Vec::new();
        }
        let time = self.clock.time;
        let frame = self.player.stats[stat::WEAPONFRAME];
        fteqw.weapon.change(number, frame, time);

        let mut drawn_as = DrawnAs::WEAPON.with(DrawnAs::NEAR).with(DrawnAs::NO_SHADOW);
        let player = fteqw.player.and_then(|place| place.checked_add(1));
        let player = player.map(EdictNumber::new);
        let entities = &fteqw.reader.entities.entities;
        let sent = player.and_then(|player| entities.get(&player));
        let is_ghost =
            sent.is_some_and(|sent| sent.model == 0 || sent.draw_flags & TRANSLUCENT != 0);
        let effects = sent.map_or(0, |sent| sent.effects);
        if effects & STEADY != 0 {
            drawn_as = drawn_as.with(DrawnAs::STEADY);
        }
        let links = &fteqw.settings.links;
        let held = DrawnEntity {
            model: number,
            drawn_as,
            shown: Shown::of(fteqw.weapon.shown(time)),
            alpha: if is_ghost { alpha * 0.5 } else { alpha },
            glow: Vec3::splat(1.0),
            ..DrawnEntity::of_model(
                name,
                Vec3::new(settings.forward, -settings.right, -settings.down),
                settings.angles,
                links.turned(settings.angles, Leaning::AsMeshes),
            )
        };
        // Only the nearest parts of a weapon that is seen through show.
        let mask = (alpha < 1.0).then(|| DrawnEntity {
            alpha: 1.0,
            shader: Some(Rc::new(Shader {
                name: b"viewmodeldepthmask".to_vec(),
                script: Some(MASK.to_vec()),
            })),
            ..held.clone()
        });
        let shell = links.shell_of(&held, effects);
        mask.into_iter().chain([held]).chain(shell).collect()
    }

    /// `V_CalcGunPositionAngle`: how far the weapon is from its place in this frame.
    fn sway(&mut self, weapon: &mut HeldWeapon, settings: GunSettings) -> Sway {
        const SHARE: f32 = 0.01;
        let time = self.clock.time;
        let walks = match self.player.onground {
            Footing::OnGround => !self.level.paused,
            Footing::InAir => false,
        };
        if walks && self.settings.view.bobcycle > 0.0 {
            weapon.walked += time - weapon.walked_until;
        }
        weapon.walked_until = time;
        let lift = if settings.lifts == 0.0 {
            0.0
        } else {
            crate::view::viewsize_lift(self.settings.view.viewsize)
        };
        if settings.swings == 0.0 {
            return Sway {
                lift,
                ..Sway::default()
            };
        }
        let predicted = self.quakeworld_view();
        let velocity = predicted.map_or(self.player.velocity, |view| view.velocity);
        let speed = velocity.with_z(0.0).length();
        let phase = weapon.walked * settings.swing_speed;
        Sway {
            left: speed * SHARE * settings.swing_side * phase.sin(),
            up: speed * SHARE * settings.swing_up * (2.0 * phase).cos(),
            lift,
        }
    }
}

const MASK: &[u8] = b"{
    noshadows
    surfaceparm nodlight
    {
        map $whiteimage
        maskcolor
        depthwrite
    }
}";
