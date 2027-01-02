// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_tent.c, CL_ParseTEnt, CL_AllocExplosion, CL_UpdateExplosions
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_parse.c, CL_MuzzleFlash

//! QuakeWorld's temporary entities, `cl_tent.c`: the explosions, the blood and the muzzle flash.

use crate::client::quakeworld::{
    BLOOD_COLOR, FLASH_AHEAD, FLASH_MINLIGHT, FLASH_RADIUS, FLASH_TIME,
};
use crate::client::{Client, Event, GameState, ParseError};
use crate::message::Reader;
use crate::models::Random;
use crate::view::AXES;
use qc_progs::Game;
use qs_sim::angle_vectors;
use qs_sim::protocol::quakeworld::{
    MAX_CLIENTS, TE_BLOOD, TE_EXPLOSION, TE_GUNSHOT, TE_LIGHTNINGBLOOD,
};
use qs_units::Vec3;

/// `R_RunParticleEffect (pos, vec3_origin, 0, 20*cnt)`: a gunshot's colour and count step.
const GUNSHOT_COLOR: i32 = 0;
/// See [`GUNSHOT_COLOR`].
const SHOT_PARTICLES: i32 = 20;
/// `R_RunParticleEffect (pos, vec3_origin, 225, 50)`: lightning blood's colour and count.
const LIGHTNING_BLOOD: (i32, i32) = (225, 50);
/// See [`FLASH_RADIUS`].
const FLASH_JITTER: i32 = 31;

/// A rocket's explosion sprite, `explosion_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Explosion {
    pub(super) origin: Vec3,
    pub(super) start: f32,
}

impl Client {
    /// `CL_ParseTEnt` (QW-14.6): QuakeWorld's gunshot and blood carry a count, lightning blood
    /// is its own, and a rocket's explosion adds its sprite; the rest are Quake's.
    pub(super) fn parse_temp_entity_quakeworld(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        if self.fteqw.is_some() {
            return self.read_temp_entity(Game::QuakeWorld, r, rand, events);
        }
        let kind = r.byte();
        let time = self.clock.time;
        match u8::try_from(kind) {
            Ok(TE_GUNSHOT | TE_BLOOD) => {
                let count = r.byte();
                let pos = r.coords();
                let color = if kind == i32::from(TE_GUNSHOT) {
                    GUNSHOT_COLOR
                } else {
                    BLOOD_COLOR
                };
                self.particles.run_effect(
                    rand,
                    time,
                    pos,
                    Vec3::from([0.0; AXES]),
                    color,
                    SHOT_PARTICLES.wrapping_mul(count),
                );
            }
            Ok(TE_LIGHTNINGBLOOD) => {
                let pos = r.coords();
                let (color, count) = LIGHTNING_BLOOD;
                self.particles
                    .run_effect(rand, time, pos, Vec3::from([0.0; AXES]), color, count);
            }
            Ok(TE_EXPLOSION) => {
                let before = r.clone();
                self.temp_entity(kind, r, rand, events)?;
                let mut again = before;
                let origin = [again.coord(), again.coord(), again.coord()];
                self.alloc_explosion(Vec3::from(origin));
            }
            _ => self.temp_entity(kind, r, rand, events)?,
        }
        Ok(())
    }

    /// `CL_AllocExplosion`: a free slot, else the one that started first.
    fn alloc_explosion(&mut self, origin: Vec3) {
        let time = self.clock.time;
        let Some(qw) = self.qw_mut() else {
            return;
        };
        let index = qw
            .placed
            .explosions
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                let mut oldest = time;
                let mut index = 0;
                for (i, ex) in qw.placed.explosions.iter().enumerate() {
                    if let Some(ex) = ex
                        && ex.start < oldest
                    {
                        oldest = ex.start;
                        index = i;
                    }
                }
                index
            });
        if let Some(slot) = qw.placed.explosions.get_mut(index) {
            *slot = Some(Explosion {
                origin,
                start: time,
            });
        }
    }

    /// `CL_MuzzleFlash` (QW-14.4): a light 18 units ahead of player `i - 1`'s origin, along
    /// its view; nothing for a number outside the players.
    pub(super) fn muzzle_flash(&mut self, i: i32, rand: &mut dyn Random) {
        let Some(player) = usize::try_from(i)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .filter(|&n| n < MAX_CLIENTS)
        else {
            return;
        };
        // `pl = &cl.frames[parsecountmod].playerstate[i-1];`
        let state = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .and_then(|qw| qw.frame(qw.packets.parsecount))
        .and_then(|f| f.playerstate.get(player).copied())
        .unwrap_or_default();
        let (forward, _, _) = angle_vectors(state.viewangles);
        let jitter = rand.rand() & FLASH_JITTER;
        let time = self.clock.time;
        let dl = self.lights.alloc(i, self.clock.time);
        dl.origin = state.origin.scaled_add(FLASH_AHEAD, forward);
        dl.radius = FLASH_RADIUS + f32::from(i16::try_from(jitter).unwrap_or(0));
        dl.minlight = FLASH_MINLIGHT;
        dl.die = time + FLASH_TIME;
    }
}
