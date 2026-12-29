// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_DrawViewModel

//! The scene handed to the renderer.

use qs_sound::Listener;

use crate::client::game_state::GameState;
use crate::client::hexen2::{Hexen2, Looks};
use crate::client::{Client, ModelIndex};
use crate::scene::{
    DrawLooks, DynamicLight, EntitySlot, ParticleTexture, Scene, SceneEntity, SceneParticle,
    StyleRates, Wearing,
};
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
        let watching = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .is_some_and(|qw| !qw.cam_draw_view_model());
        // H2-25.2: Hexen II's "`//rjr (cl.items & IT_INVISIBILITY) ||`" draws it while invisible.
        let unseen = match &self.state {
            GameState::Hexen2(_) => false,
            GameState::Quake | GameState::QuakeWorld(_) => true,
        } && self.player.items & IT_INVISIBILITY != 0;
        if watching || unseen || self.body() != Body::Alive {
            refdef.weapon.model = ModelIndex::NONE;
        }
        if let Some(h2) = match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            // H2-21.4: `r_origin`, which the next frame's snow reads.
            h2.set_view_origin(refdef.origin);
        }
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
        let h2 = match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        };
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
                looks: h2.and_then(|h| h.static_looks(j)).map(Looks::draw),
            })
            .collect();
        let blend = self.blend();
        Scene {
            time: self.clock.time,
            maxclients: self.level.maxclients,
            entities: self.drawn.entities.clone(),
            statics,
            // VIEW-6.8: QuakeWorld's `V_RenderView` has no second view, nor Hexen II's
            // (H2-25.8).
            stereo: match self.state {
                GameState::Quake => self.view.stereo(&refdef, self.settings.view.lcd),
                GameState::QuakeWorld(_) | GameState::Hexen2(_) => None,
            },
            view: refdef,
            weapon_poses,
            weapon_alpha: self.drawn.weapon.alpha,
            weapon_looks: match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .map(|h2| {
                let (_, colorshade) = h2.view_looks();
                DrawLooks {
                    drawflags: i32::from(h2.weapon_drawflags(self.level.viewentity)),
                    colorshade,
                    ..DrawLooks::default()
                }
            }),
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
            particles: match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .map_or_else(
                || {
                    self.particles
                        .active()
                        .iter()
                        .map(|p| SceneParticle {
                            origin: p.origin,
                            color: u8::try_from(p.color & PALETTE_MASK).unwrap_or(0),
                            ..SceneParticle::default()
                        })
                        .collect()
                },
                Hexen2::scene_particles,
            ),
            particle_texture: match self.state {
                GameState::Hexen2(_) => ParticleTexture::Hexen2,
                GameState::Quake | GameState::QuakeWorld(_) => ParticleTexture::Quake,
            },
            lightstyles: self.level.lightstyles.clone(),
            style_rates: match self.state {
                GameState::Hexen2(_) => StyleRates::Hexen2,
                GameState::Quake | GameState::QuakeWorld(_) => StyleRates::Quake,
            },
            colors: self.level.scores.iter().map(|score| score.colors).collect(),
            wearing: match &self.state {
                GameState::QuakeWorld(qw) => qw.wearing(),
                GameState::Hexen2(h2) => h2.wearing(),
                GameState::Quake => Wearing::Colors,
            },
        }
    }
}
