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
use crate::scene::{DynamicLight, EntitySlot, Scene, SceneEntity, SceneParticle};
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
        let (held, sway) = self.link_weapon(&refdef);
        if self.fteqw.is_some() {
            refdef.weapon.model = ModelIndex::NONE;
        }
        // H2-21.4: `r_origin`, which the next frame's snow reads.
        self.state.set_view_origin(refdef.origin);
        let weapon_poses = if refdef.weapon.model == ModelIndex::NONE {
            None
        } else {
            self.drawn.weapon.model = refdef.weapon.model.get();
            self.drawn.weapon.frame = refdef.weapon.frame;
            // CLIENT-9.8: the weapon takes the view entity's LERP_FINISH.
            self.drawn.weapon.lerpflags.finish = self
                .entities
                .get(self.level.viewentity)
                .and_then(|e| e.lerpflags.finish);
            self.alias_poses_for_weapon()
        };

        let blend = self.blend();
        let fteqw = self.fteqw.as_deref();
        let still_parts = fteqw
            .into_iter()
            .flat_map(|fteqw| fteqw.still_parts.iter().copied());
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
                alpha: e.alpha,
                scale: e.scale,
                looks: self.state.static_looks(j),
            })
            .chain(still_parts)
            .collect();
        let drawn = fteqw
            .into_iter()
            .flat_map(|fteqw| fteqw.drawn.iter().cloned());
        Scene {
            time: self.clock.time,
            maxclients: self.level.maxclients,
            entities: self.drawn.entities.clone(),
            statics,
            // VIEW-6.8: QuakeWorld's `V_RenderView` has no second view, nor Hexen II's
            // (H2-25.8).
            stereo: self
                .state
                .has_second_view()
                .then(|| self.view.stereo(&refdef, self.settings.view.lcd))
                .flatten(),
            view: refdef,
            weapon_poses,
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
            drawn: drawn.chain(held).collect(),
            still: fteqw.map_or_else(Vec::new, |fteqw| fteqw.still.clone()),
            sway,
        }
    }

    /// The particles alive: Hexen II keeps its own.
    fn scene_particles(&self) -> Vec<SceneParticle> {
        match &self.state {
            GameState::Hexen2(h2) => h2.scene_particles(),
            GameState::Quake | GameState::QuakeWorld(_) => self
                .particles
                .active()
                .iter()
                .map(|p| SceneParticle {
                    origin: p.origin,
                    color: u8::try_from(p.color & PALETTE_MASK).unwrap_or(0),
                    ..SceneParticle::default()
                })
                .collect(),
        }
    }
}
