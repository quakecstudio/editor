// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_ents.c, CL_NewDlight, CL_LinkPacketEntities, CL_AddFlagModels, CL_LinkPlayers, CL_EmitEntities

//! What QuakeWorld's client draws each frame (`docs/spec/quakeworld.md`, QW-14.16): the
//! players of the latest packet, the others where their half move takes them, and the packet
//! entities of the frame read last, each with the lights its effects make, the trail its model
//! leaves and a carried flag.

use super::{Client, MAX_EXPLOSIONS, PITCH_SCALE, ParseError, PlayerNum, ROLL_SCALE, Stage};
use crate::client::quakeworld::entities::{EntityState, Projectile, scene_entity};
use crate::client::quakeworld::temp_entities::Explosion;
use qc_builtins::math::anglemod;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_sim::angle_vectors;
use qs_sim::protocol::quakeworld::MAX_CLIENTS;
use qs_sim::quakeworld_client::Role;
use qs_units::{Axis, Vec3};

use crate::client::{Event, GameState, ModelIndex};
use crate::models::{Models, Random, flags};
use crate::particles::{Trail, TrailSpacing};
use crate::scene::SceneEntity;

/// QuakeWorld's entity effects (`QW/client/model.h`).
const EF_BRIGHTLIGHT: i32 = 4;
const EF_DIMLIGHT: i32 = 8;
const EF_FLAG1: i32 = 16;
const EF_FLAG2: i32 = 32;
const EF_BLUE: i32 = 64;
const EF_RED: i32 = 128;
/// `200 + (rand()&31)`: a light's radius, and `400` a bright one's.
const LIGHT_RADIUS: f32 = 200.0;
const BRIGHT_RADIUS: f32 = 400.0;
const LIGHT_JITTER: i32 = 31;
/// `origin[2] + 16`: a bright light's height.
const BRIGHT_UP: f32 = 16.0;
/// `CL_NewDlight (..., 0.1, ...)`: an effect's light lasts a tenth of a second.
const EFFECT_LIGHT_TIME: f32 = 0.1;
/// A rocket's light, `dl->radius = 200; dl->die = cl.time + 0.1;`.
const ROCKET_LIGHT: (f32, f32) = (200.0, 0.1);
/// `if ( abs(old_origin[i] - ent->origin[i]) > 128)`: "no trail if too far", the float
/// difference truncated to the `int` `abs` takes.
const TRAIL_DISTANCE: i32 = 128;
/// `autorotate = anglemod(100*cl.time);`, the degrees a second a rotating model turns.
const ROTATE_SPEED: f32 = 100.0;
/// `progs/flag.mdl`, `cl_flagindex`.
const FLAG_MODEL: &str = "progs/flag.mdl";
/// `f = 14;`: how far behind the player a flag hangs.
const FLAG_BEHIND: f32 = 14.0;
/// `22*v_right[i]`, `newent->origin[2] -= 16;` and `newent->angles[2] -= 45;`.
const FLAG_RIGHT: f32 = 22.0;
const FLAG_DOWN: f32 = 16.0;
const FLAG_TILT: f32 = 45.0;

/// What a frame placed in the world beside the players.
#[derive(Clone, Debug)]
pub(super) struct Placed {
    /// The entity slots this frame links, `cl_visedicts`: `CL_EmitEntities` starts the list
    /// empty, so a slot not linked again is not drawn.
    pub(super) slots: Vec<usize>,
    /// Where each packet entity was drawn last frame, `cl_oldvisedicts`' keys and origins.
    pub(super) old_origins: Vec<(usize, Vec3)>,
    /// The flags the players carry this frame, `CL_AddFlagModels`' entities.
    pub(super) flags: Vec<SceneEntity>,
    pub(super) projectiles: Vec<Projectile>,
    pub(super) explosions: Vec<Option<Explosion>>,
}

impl Default for Placed {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            old_origins: Vec::new(),
            flags: Vec::new(),
            projectiles: Vec::new(),
            explosions: vec![None; MAX_EXPLOSIONS],
        }
    }
}

impl Client {
    /// `CL_EmitEntities` (QW-14.16): for an active client with a valid frame, the players,
    /// then the packet entities; the projectiles and the temporary entities follow after the
    /// relink.
    ///
    /// # Errors
    ///
    /// A clipnode outside a hull in a player's prediction, `Sys_Error`.
    pub(super) fn emit_entities(
        &mut self,
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Ok(());
        };
        qw.placed.flags.clear();
        if qw.connection.stage != Stage::Active || qw.packets.validsequence == 0 {
            return Ok(());
        }
        qw.placed.slots.clear();
        self.clock.messages = [self.clock.time, self.clock.messages[0]];
        if self.fteqw.is_some() {
            self.view_own_player()?;
        } else {
            self.link_players(rand)?;
            self.link_packet_entities(rand);
            self.unlink_the_rest();
        }
        self.draw_player_skins(models, events);
        Ok(())
    }

    /// `R_DrawAliasModel`'s players (QW-25.7): each entity linked this frame but the client's
    /// own, drawn with `progs/player.mdl` and a player's colormap, `ent->scoreboard`, has that
    /// player's skin found when it has none.
    fn draw_player_skins(&mut self, models: &mut dyn Models, events: &mut Vec<Event>) {
        let Some(qw) = (match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return;
        };
        let own = qw.playernum.entity();
        let wearers: Vec<usize> = qw
            .placed
            .slots
            .iter()
            .filter(|&&n| n != own)
            .filter_map(|&n| self.entities.get(n))
            .filter(|ent| self.is_player_model(ModelIndex::new(ent.model)))
            .filter_map(|ent| usize::try_from(ent.colormap).ok()?.checked_sub(1))
            .collect();
        for i in wearers {
            self.draw_player_skin(i, models, events);
        }
    }

    /// `cl_numvisedicts = 0;`: each slot this frame did not link loses its model, as the
    /// relink drops a slot the latest message did not name, whether or not the clock moved.
    fn unlink_the_rest(&mut self) {
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return;
        };
        let mut linked = vec![false; self.entities.len()];
        for &n in &qw.placed.slots {
            if let Some(slot) = linked.get_mut(n) {
                *slot = true;
            }
        }
        for (ent, linked) in self.entities.iter_mut().zip(linked).skip(1) {
            if !linked && ent.has_model() {
                ent.model = 0;
                ent.lerpflags.reset_move = true;
                ent.lerpflags.reset_anim = true;
            }
        }
    }

    /// The view from the client's own player of the packet read last. The entities themselves are
    /// linked with the others of FTEQW's server (FTENET-10).
    fn view_own_player(&mut self) -> Result<(), ParseError> {
        let qw = self.qw_reading()?;
        let playernum = qw.playernum.index();
        let own = qw
            .frame(qw.connection.netchan.incoming())
            .and_then(|frame| frame.playerstate.get(playernum));
        let own = own.copied().unwrap_or_default();
        qw.placed.slots = (1..=MAX_CLIENTS).collect();
        self.place_view(&own);
        Ok(())
    }

    /// `CL_LinkPlayers` (QW-14.16): each player of the frame of `cl.parsecount` with the light
    /// its effects make; the client's own is the view's, at `cl.simorg`; each other one with a
    /// model is drawn leaning as it moves, where half the time since its move takes it under
    /// `cl_predict_players`, with the flag it carries.
    fn link_players(&mut self, rand: &mut dyn Random) -> Result<(), ParseError> {
        let life = self.life();
        let intermission = self.level.intermission;
        let view_settings = self.settings.view;
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Ok(());
        };
        let playertime = qw.player_time();
        let parsecount = qw.packets.parsecount;
        let playernum = qw.playernum.index();
        let states = qw
            .frame(parsecount)
            .map_or_default(|f| f.playerstate.clone());
        let view_message = qw
            .frame(qw.connection.netchan.incoming())
            .and_then(|f| f.playerstate.get(playernum))
            .copied()
            .unwrap_or_default();
        let simorg = qw.prediction.simorg;
        let mut placed = Vec::new();
        for (j, state) in states.iter().enumerate().take(MAX_CLIENTS) {
            // "not present this frame"
            if state.messagenum != parsecount {
                continue;
            }
            // "spawn light flashes, even ones coming from invisible objects"
            let key = i32::try_from(j).unwrap_or(0);
            placed.push((key, state.origin, state.effects));
            // "the player object never gets added"
            if j == playernum {
                continue;
            }
            if state.modelindex == 0 {
                continue;
            }
            // QW-19.8: `if (!Cam_DrawPlayer(j)) continue;`.
            if !self.qw_reading()?.cam_draw_player(j) {
                continue;
            }
            let pitch = -state.viewangles[0] / PITCH_SCALE;
            let yaw = state.viewangles[1];
            let angles = [
                pitch,
                yaw,
                view_settings.calc_roll([pitch, yaw, 0.0], state.velocity) * ROLL_SCALE,
            ];
            let qw = self.qw_reading()?;
            let origin = match qw.half_move(state, playertime) {
                // "predict players movement"
                Some(command) => {
                    // `state->command.msec = msec;`, kept in the frame.
                    if let Some(kept) = qw
                        .frame_mut(parsecount)
                        .and_then(|f| f.playerstate.get_mut(j))
                    {
                        kept.command.msec = command.msec;
                    }
                    let physents = qw.solid_players(PlayerNum::new(j));
                    qw.predict_usercmd(state, command, (Role::Player, life), &physents)
                        .map_err(|e| ParseError::Predict(e.to_string()))?
                        .origin
                }
                None => state.origin,
            };
            let n = j.saturating_add(1);
            self.place_entity(
                n,
                &EntityState {
                    number: n,
                    modelindex: state.modelindex,
                    frame: state.frame,
                    // `if (state->modelindex == cl_playerindex) ent->scoreboard = info;`:
                    // only the player's model wears its skin (QW-25.7).
                    colormap: if self.is_player_model(ModelIndex::new(state.modelindex)) {
                        i32::try_from(n).unwrap_or(0)
                    } else {
                        0
                    },
                    skin: state.skin,
                    effects: 0,
                    origin,
                    angles,
                },
            );
            if state.effects & EF_FLAG1 != 0 {
                self.add_flag_model(origin, angles, state.frame, 0);
            } else if state.effects & EF_FLAG2 != 0 {
                self.add_flag_model(origin, angles, state.frame, 1);
            }
        }
        for (key, origin, effects) in placed {
            self.effect_light(key, origin, effects, rand);
        }
        self.place_view(&view_message);
        if intermission == 0 {
            let n = playernum.saturating_add(1);
            let own = states.get(playernum).copied().unwrap_or_default();
            let angles = self.player.viewangles;
            self.place_entity(
                n,
                &EntityState {
                    number: n,
                    modelindex: own.modelindex,
                    frame: own.frame,
                    colormap: i32::try_from(n).unwrap_or(0),
                    skin: own.skin,
                    effects: 0,
                    origin: simorg,
                    angles,
                },
            );
        }
        Ok(())
    }

    /// `CL_LinkPacketEntities` (QW-14.16): each entity of the frame of the packet read last
    /// with the light its effects make, then, with a model, drawn where it is, "no
    /// interpolation right now", wearing a player's colours only on that player's model,
    /// and leaving its model's trail from where it was drawn last frame, none when it was not
    /// or moved more than 128 units on an axis.
    fn link_packet_entities(&mut self, rand: &mut dyn Random) {
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return;
        };
        let pack = qw
            .frame(qw.connection.netchan.incoming())
            .map_or_default(|f| f.packet_entities.clone());
        let old = core::mem::take(&mut qw.placed.old_origins);
        let mut drawn = Vec::new();
        let time = self.clock.time;
        for s1 in &pack {
            let key = i32::try_from(s1.number).unwrap_or(0);
            self.effect_light(key, s1.origin, s1.effects, rand);
            // "if set to invisible, skip"
            if s1.modelindex == 0 {
                continue;
            }
            let wears_colours = usize::try_from(s1.colormap)
                .is_ok_and(|c| (1..MAX_CLIENTS).contains(&c))
                && self
                    .level
                    .model_names
                    .get(s1.modelindex)
                    .map(String::as_str)
                    == Some(super::PLAYER_MODEL);
            let colormap = if wears_colours { s1.colormap } else { 0 };
            let model_flags = self
                .level
                .models
                .get(s1.modelindex)
                .and_then(Option::as_ref)
                .map_or(0, |m| m.flags);
            // "rotate binary objects locally"
            let angles = if model_flags & flags::ROTATE != 0 {
                [0.0, anglemod(ROTATE_SPEED * time), 0.0]
            } else {
                s1.angles
            };
            self.place_entity(
                s1.number,
                &EntityState {
                    colormap,
                    effects: 0,
                    angles,
                    ..*s1
                },
            );
            drawn.push((s1.number, s1.origin));
            // "add automatic particle trails"
            if model_flags == 0 {
                continue;
            }
            // "scan the old entity display list for a matching"
            let Some(&(_, mut old_origin)) = old.iter().find(|(number, _)| *number == s1.number)
            else {
                // "not in last message"
                continue;
            };
            let moved = old_origin - s1.origin;
            if Axis::ALL
                .into_iter()
                .any(|axis| float_to_int(moved[axis]).wrapping_abs() > TRAIL_DISTANCE)
            {
                old_origin = s1.origin;
            }
            let trail = [
                (flags::ROCKET, Trail::Rocket),
                (flags::GRENADE, Trail::Smoke),
                (flags::GIB, Trail::Blood),
                (flags::ZOMGIB, Trail::SlightBlood),
                (flags::TRACER, Trail::Tracer),
                (flags::TRACER2, Trail::Tracer2),
                (flags::TRACER3, Trail::Voor),
            ]
            .into_iter()
            .find(|&(flag, _)| model_flags & flag != 0);
            if let Some((_, trail)) = trail {
                self.particles.rocket_trail(
                    rand,
                    time,
                    (old_origin, s1.origin),
                    trail,
                    TrailSpacing::Normal,
                );
                if trail == Trail::Rocket {
                    let dl = self.lights.alloc(key, self.clock.time);
                    dl.origin = s1.origin;
                    dl.radius = ROCKET_LIGHT.0;
                    dl.die = time + ROCKET_LIGHT.1;
                }
            }
        }
        if let Some(qw) = self.qw_mut() {
            qw.placed.old_origins = drawn;
        }
    }

    /// `CL_NewDlight` for an entity's effects (QW-14.16): red and blue together, blue, red,
    /// bright and dim, the first that is set, a tenth of a second at the entity, a bright light
    /// 16 units up and twice as wide.
    fn effect_light(&mut self, key: i32, origin: Vec3, effects: i32, rand: &mut dyn Random) {
        let bright = effects & (EF_BLUE | EF_RED) == 0 && effects & EF_BRIGHTLIGHT != 0;
        let lit = effects & (EF_BLUE | EF_RED | EF_BRIGHTLIGHT | EF_DIMLIGHT) != 0;
        if !lit {
            return;
        }
        let jitter = int_to_float(rand.rand() & LIGHT_JITTER);
        let (radius, up) = if bright {
            (BRIGHT_RADIUS, BRIGHT_UP)
        } else {
            (LIGHT_RADIUS, 0.0)
        };
        let time = self.clock.time;
        let dl = self.lights.alloc(key, self.clock.time);
        dl.origin = origin.with_z(origin.z() + up);
        dl.radius = radius + jitter;
        dl.die = time + EFFECT_LIGHT_TIME;
    }

    /// `CL_AddFlagModels (ent, team)` (QW-14.16): `progs/flag.mdl` in skin `team`, behind the
    /// player by 14 units and more in its pain and attack frames, 22 to its right and 16 down,
    /// tilted 45 degrees; nothing when the level has no flag model.
    fn add_flag_model(&mut self, origin: Vec3, angles: [f32; 3], frame: i32, team: i32) {
        let flag = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .and_then(|qw| qw.model_names.iter().position(|n| n == FLAG_MODEL))
        .map(|i| i.saturating_add(1));
        let Some(flag) = flag else {
            return;
        };
        let f = FLAG_BEHIND + flag_lag(frame);
        let (mut forward, right, _) = angle_vectors(angles);
        // "reverse z component"
        forward[Axis::Z] = -forward.z();
        let mut at = origin - forward * f + right * FLAG_RIGHT;
        at[Axis::Z] -= FLAG_DOWN;
        let mut entity: SceneEntity =
            scene_entity(flag, at, [angles[0], angles[1], angles[2] - FLAG_TILT], 0);
        entity.skin = team;
        if let Some(qw) = self.qw_mut() {
            qw.placed.flags.push(entity);
        }
    }
}

/// `CL_AddFlagModels`' extra distance behind the player for each run of its frames, first and
/// last, in id's order: the axe pain frames 29 to 34, the pain frames 35 to 40, then the nail,
/// light, rocket and shotgun attacks.
const FLAG_LAGS: [(i32, i32, f32); 16] = [
    (29, 29, 2.0),
    (30, 30, 8.0),
    (31, 31, 12.0),
    (32, 32, 11.0),
    (33, 33, 10.0),
    (34, 34, 4.0),
    (35, 35, 2.0),
    (36, 36, 10.0),
    (37, 37, 10.0),
    (38, 38, 8.0),
    (39, 39, 4.0),
    (40, 40, 2.0),
    (103, 104, 6.0),
    (105, 106, 6.0),
    (107, 112, 7.0),
    (112, 118, 7.0),
];

/// `CL_AddFlagModels`' extra distance behind the player in frame `frame`, the first run of
/// [`FLAG_LAGS`] that holds it.
fn flag_lag(frame: i32) -> f32 {
    FLAG_LAGS
        .iter()
        .find(|&&(first, last, _)| (first..=last).contains(&frame))
        .map_or(0.0, |&(_, _, lag)| lag)
}
