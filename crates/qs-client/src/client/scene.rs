// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_DrawViewModel

//! The scene handed to the renderer.

use qs_sound::Listener;

use crate::client::game_state::GameState;
use crate::client::{Client, ModelIndex};
use crate::scene::{DynamicLight, EntitySlot, Paint, Scene, SceneEntity, SceneParticle};
use crate::view::Body;

/// `IT_INVISIBILITY`, which hides the view model (REND-4.11).
pub(super) const IT_INVISIBILITY: i32 = 524_288;
/// The bits of a palette index.
const PALETTE_MASK: i32 = 255;

impl Client {
    /// The scene after [`Client::frame`]: what the renderer draws.
    #[must_use]
    pub fn scene(&mut self) -> Scene {
        let mut refdef = self.render_view();
        // `S_Update (r_origin, vpn, vright, vup)`: what the next frame's sounds are heard by.
        self.heard.sounds.listener = Listener::looking(refdef.origin, refdef.angles);
        // H2-17.8: `R_DrawViewModel` lights the view model before it decides not to draw it.
        self.drawn.view_model_origin =
            (refdef.weapon.model != ModelIndex::NONE).then_some(refdef.weapon.origin);
        // `R_DrawViewModel`: no weapon while invisible or dead (REND-4.11), nor for a
        // QuakeWorld spectator but from a player's eyes, `!Cam_DrawViewModel()` (QW-19.8).
        let watching = self.state.watches_without_weapon();
        // H2-25.2: Hexen II's "`//rjr (cl.items & IT_INVISIBILITY) ||`" draws it while invisible.
        let unseen =
            self.state.hides_invisible_weapon() && self.player.items & IT_INVISIBILITY != 0;
        if watching || unseen || self.body() != Body::Alive {
            refdef.weapon.model = ModelIndex::NONE;
        }
        // H2-21.4: `r_origin`, which the next frame's snow reads.
        self.state.set_view_origin(refdef.origin);
        let (weapon_poses, weapon_animation) = if refdef.weapon.model == ModelIndex::NONE {
            (None, None)
        } else {
            let model = refdef.weapon.model.get();
            if self.drawn.weapon.model != model {
                // `CL_LinkViewModel`: "if the model changed, reset everything."
                self.drawn.weapon.lerp.animation = None;
            }
            self.drawn.weapon.model = model;
            self.drawn.weapon.frame = refdef.weapon.frame;
            // CLIENT-9.8: the weapon takes the view entity's LERP_FINISH.
            self.drawn.weapon.lerpflags.finish = self
                .entities
                .get(self.level.viewentity)
                .and_then(|e| e.lerpflags.finish);
            (self.alias_poses_for_weapon(), self.animation_for_weapon())
        };

        let mut entities = self.drawn.entities.clone();
        let (held, in_hand) = self
            .fteqw
            .as_ref()
            .map_or_default(|told| told.in_hand(&refdef));
        entities.extend(in_hand);
        let still = self
            .fteqw
            .iter()
            .flat_map(|told| told.still().iter().cloned());
        let statics = self
            .statics
            .iter()
            .enumerate()
            .map(|(j, e)| SceneEntity {
                entity: EntitySlot::NONE,
                model: ModelIndex::new(e.model),
                origin: e.origin,
                angles: e.angles,
                frame: e.frame,
                colormap: 0,
                skin: e.skin,
                syncbase: 0.0,
                poses: None,
                animation: None,
                alpha: e.alpha,
                scale: e.scale,
                looks: self.state.static_looks(j),
                paint: Paint::default(),
            })
            .chain(still)
            .collect();
        let blend = self.blend();
        Scene {
            time: self.clock.time,
            maxclients: self.level.maxclients,
            entities,
            statics,
            held,
            // VIEW-6.8: QuakeWorld's `V_RenderView` has no second view, nor Hexen II's
            // (H2-25.8).
            stereo: self
                .state
                .has_second_view()
                .then(|| self.view.stereo(&refdef, self.settings.view.lcd))
                .flatten(),
            view: refdef,
            weapon_poses,
            weapon_animation,
            weapon_alpha: self.drawn.weapon.alpha,
            weapon_looks: self.state.weapon_looks(self.level.viewentity),
            blend,
            lights: self
                .lights
                .slots
                .iter()
                .filter(|l| l.die >= self.clock.time && l.radius != 0.0)
                .map(|l| DynamicLight {
                    origin: l.origin,
                    radius: l.radius,
                    minlight: l.minlight,
                    color: l.color,
                    kind: l.kind,
                })
                .collect(),
            particles: self.scene_particles(),
            particle_texture: self.state.particle_texture(),
            lightstyles: self.level.lightstyles.clone(),
            style_rates: self.style_rates(),
            style_colors: self.style_colors(),
            colors: self.level.scores.iter().map(|score| score.colors).collect(),
            wearing: self.state.wearing(),
        }
    }

    /// The particles alive: Hexen II has its own too.
    fn scene_particles(&self) -> Vec<SceneParticle> {
        let quake = self.particles.active().iter().map(|p| SceneParticle {
            origin: p.origin,
            color: u8::try_from(p.color & PALETTE_MASK).unwrap_or(0),
            ..SceneParticle::default()
        });
        match &self.state {
            // The ones of FTE's effects are Quake's.
            GameState::Hexen2(h2) => h2.scene_particles().into_iter().chain(quake).collect(),
            GameState::Quake | GameState::QuakeWorld(_) => quake.collect(),
        }
    }
}
