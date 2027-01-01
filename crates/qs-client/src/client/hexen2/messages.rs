// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_parse.c, CL_EntityNum, CL_ParseStartSoundPacket, CL_ParseServerInfo, CL_ParseClientdata, CL_ParseStatic, CL_ParseStaticSound, CL_Plaque, CL_ParticleExplosion, CL_ParseRainEffect, CL_ParseServerMessage
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/r_part.c, R_ParseParticleEffect2, R_ParseParticleEffect3, R_ParseParticleEffect4

//! Hexen II's messages, `cl_parse.c`: what each `svc_` command changes (H2-18).

use crate::client::hexen2::effect_run::{EffectSlot, H2_CLIENT_MODELS};
use crate::client::hexen2::{
    ANGLE_STEPS, BE_ON, GAME_DEATHMATCH, H2_MAX_MODELS, H2_MAX_SOUNDS, Hexen2, Intro,
    SCOREBOARD_NAME, StringLine, standardize,
};
use crate::client::limits::CLIENT_MAX_SCOREBOARD;
use crate::client::scoreboard::Score;
use crate::client::{
    CLIENT_MAX_EDICTS, Client, Event, GameState, ParseError, SoundRef, SoundStart, stat,
};
use crate::entity::Entity;
use crate::message::{
    PARTICLE_DIRECTION_STEP, PARTICLE_EXPLOSION_MARKER, Reader, SND_ATTENUATION,
    SND_PACKET_ATTENUATION, SND_PACKET_VOLUME, SND_VOLUME, SOUND_ATTENUATION_STEP,
    SOUND_CHANNEL_MASK, SOUND_CHANNEL_SHIFT, SOUND_VOLUME_FULL, SU_ARMOR, SU_IDEALPITCH,
    SU_INWATER, SU_ONGROUND, SU_PUNCH1, SU_VELOCITY1, SU_VIEWHEIGHT, SU_WEAPON, SU_WEAPONFRAME,
    SVC_CDTRACK, SVC_CENTERPRINT, SVC_CLIENTDATA, SVC_DAMAGE, SVC_DISCONNECT, SVC_FOUNDSECRET,
    SVC_INTERMISSION, SVC_KILLEDMONSTER, SVC_LIGHTSTYLE, SVC_NOP, SVC_PARTICLE, SVC_PRINT,
    SVC_SERVERINFO, SVC_SETANGLE, SVC_SETPAUSE, SVC_SETVIEW, SVC_SIGNONNUM, SVC_SOUND,
    SVC_SPAWNBASELINE, SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STOPSOUND, SVC_STUFFTEXT,
    SVC_TEMP_ENTITY, SVC_TIME, SVC_UPDATECOLORS, SVC_UPDATEFRAGS, SVC_UPDATENAME, SVC_UPDATESTAT,
    SVC_VERSION, StringEnd, U_SIGNAL, U_SIGNAL_BITS, VELOCITY_STEP,
};
use crate::models::{Models, Random};
use crate::particles::EXPLOSION_PARTICLES;
use crate::view::{Dialect, FULL_TURN, Footing, HALF_TURN, Hit};
use qc_edict::SoundEntity;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_sim::protocol::hexen2::{
    PROTOCOL_RAVEN_111, PROTOCOL_RAVEN_112, PROTOCOL_UQE_113, SND_OVERFLOW, SND_OVERFLOW2,
    SU_IDEALROLL, SVC_CLEAR_EDICTS, SVC_CLEAR_VIEW_FLAGS, SVC_END_EFFECT, SVC_MIDI_NAME,
    SVC_MOD_NAME, SVC_PARTICLE_EXPLOSION, SVC_PARTICLE2, SVC_PARTICLE3, SVC_PARTICLE4, SVC_PLAQUE,
    SVC_RAINEFFECT, SVC_REFERENCE, SVC_SET_VIEW_FLAGS, SVC_SET_VIEW_TINT, SVC_SETANGLE_INTERPOLATE,
    SVC_SKYBOX, SVC_SOUND_UPDATE_POS, SVC_START_EFFECT, SVC_TOGGLE_STATBAR, SVC_UPDATE_INV,
    SVC_UPDATE_KINGOFHILL, SVC_UPDATECLASS,
};
use qs_sound::Playing;
use qs_units::{Axis, Vec3};

/// `MAX_SOUNDS_OLD`, what `SND_OVERFLOW` adds (H2-18.6).
const MAX_SOUNDS_OLD: i32 = 256;
/// `MAX_SOUNDS_H2MP`, what `SND_OVERFLOW2` adds (H2-18.6).
const MAX_SOUNDS_H2MP: i32 = 512;
/// `MAX_STYLESTRING`, which `q_strlcpy` keeps a light style to with its NUL (H2-18.9).
const STYLE_STRING: usize = 64;
/// `cl.midi_name[128]` (H2-18.9).
const MIDI_NAME: usize = 128;
/// `for (i = 0; i < 3; i++)`'s `i` after the loop, which `CL_ParseClientdata` compares the
/// items with: "`if (bits & SU_ITEMS)`" is commented out (H2-18.4).
const STALE_ITEMS: i32 = 3;

impl Client {
    /// `CL_EntityNum` with the Hexen II slot beside it.
    pub(super) fn h2_entity_num(&mut self, h2: &mut Hexen2, num: i32) -> Result<usize, ParseError> {
        let n = self.entity_num(num)?;
        h2.slot_mut(n);
        Ok(n)
    }

    /// `CL_ParseServerMessage` (H2-18.1): each command of the message until its end, a byte
    /// with its high bit an entity update; a read past the end, or a command Hexen II does not
    /// read, is an error.
    pub(in crate::client) fn read_message_hexen2(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let Some(mut h2) = self.state.take_hexen2() else {
            return Ok(());
        };
        let read = self.read_hexen2_commands(&mut h2, bytes, models, rand, events);
        self.state = GameState::Hexen2(h2);
        read
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per server command, in cl_parse.c's order, reads best whole"
    )]
    fn read_hexen2_commands(
        &mut self,
        h2: &mut Hexen2,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        // "`cl.onground = false;	// unless the server says otherwise`"
        self.player.onground = Footing::InAir;
        let mut r = Reader::new(bytes).with_string_end(StringEnd::Nul);
        let mut stuffed = Vec::new();
        loop {
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if r.done() {
                self.run_stuffed_text(&stuffed, Dialect::Hexen2, events);
                return Ok(());
            }
            let cmd = r.byte();
            if cmd & U_SIGNAL != 0 {
                self.parse_update_hexen2(h2, &mut r, cmd & U_SIGNAL_BITS, rand)?;
                continue;
            }
            match cmd {
                SVC_NOP | SVC_TOGGLE_STATBAR => {}
                SVC_TIME => {
                    self.clock.messages[1] = self.clock.messages[0];
                    self.clock.messages[0] = r.float();
                }
                SVC_CLIENTDATA => {
                    let bits = r.short();
                    self.parse_clientdata_hexen2(h2, &mut r, bits);
                }
                SVC_VERSION => {
                    let v = r.long();
                    if !(PROTOCOL_RAVEN_111..=PROTOCOL_UQE_113).contains(&v) {
                        return Err(ParseError::ServerProtocol(v));
                    }
                    h2.protocol = v;
                    events.push(Event::Print(
                        format!("Server using protocol {v}\n").into_bytes(),
                    ));
                }
                SVC_DISCONNECT => {
                    self.run_stuffed_text(&stuffed, Dialect::Hexen2, events);
                    events.push(Event::StopAllSounds);
                    events.push(Event::Disconnect);
                    return Ok(());
                }
                SVC_PRINT => {
                    let text = r.string();
                    // H2-24.6: "`if (intro_playing) { MSG_ReadString (); break; }`".
                    if h2.intro == Intro::Absent {
                        events.push(Event::Print(text));
                    }
                }
                SVC_CENTERPRINT => events.push(Event::CenterPrint(r.string())),
                SVC_STUFFTEXT => stuffed.extend_from_slice(&r.string()),
                SVC_DAMAGE => {
                    let armor = r.byte();
                    let blood = r.byte();
                    let from = r.coords();
                    let entity = self
                        .entities
                        .get(self.level.viewentity)
                        .copied()
                        .unwrap_or_default();
                    let hit = Hit {
                        armor,
                        blood,
                        from,
                        origin: entity.origin,
                        angles: entity.angles,
                    };
                    self.view
                        .damage(self.clock.time, &hit, Dialect::Hexen2, &self.settings.view);
                }
                SVC_SERVERINFO => self.parse_serverinfo_hexen2(h2, &mut r, models, events)?,
                SVC_SETANGLE => self.player.viewangles = [r.angle(), r.angle(), r.angle()],
                SVC_SETANGLE_INTERPOLATE => {
                    let target = [r.angle(), r.angle(), r.angle()];
                    for (view, new) in self.player.viewangles.iter_mut().zip(target) {
                        let mut delta = standardize(new) - standardize(*view);
                        if delta > HALF_TURN {
                            delta -= FULL_TURN;
                        } else if delta < -HALF_TURN {
                            delta += FULL_TURN;
                        }
                        *view = standardize(*view + delta / ANGLE_STEPS);
                    }
                }
                SVC_SETVIEW => self.level.viewentity = usize::try_from(r.short()).unwrap_or(0),
                SVC_LIGHTSTYLE => {
                    let i = r.byte();
                    let mut style = r.string();
                    style.truncate(STYLE_STRING.saturating_sub(1));
                    self.set_light_style(i, style)?;
                }
                SVC_SOUND => {
                    if let Some(sound) = self.parse_sound_hexen2(&mut r)? {
                        events.push(self.started(sound));
                    }
                }
                SVC_SOUND_UPDATE_POS => {
                    let channel = r.short();
                    let entity = channel >> SOUND_CHANNEL_SHIFT;
                    if usize::try_from(entity).is_ok_and(|e| e > CLIENT_MAX_EDICTS) {
                        return Err(ParseError::SoundEntity(entity));
                    }
                    let origin = r.coords();
                    events.push(Event::SoundPosition {
                        entity: SoundEntity::new(entity),
                        channel: channel & SOUND_CHANNEL_MASK,
                        origin,
                    });
                }
                SVC_STOPSOUND => {
                    let i = r.short();
                    events.push(Event::StopSound {
                        entity: SoundEntity::new(i >> SOUND_CHANNEL_SHIFT),
                        channel: i & SOUND_CHANNEL_MASK,
                    });
                }
                SVC_UPDATENAME => {
                    let i = r.byte();
                    let mut name = r.string();
                    name.truncate(SCOREBOARD_NAME.saturating_sub(1));
                    self.score_mut(i)?.name = name;
                }
                SVC_UPDATECLASS => {
                    let i = r.byte();
                    let class = r.byte_u8();
                    self.score_mut(i)?;
                    if let Some(slot) = usize::try_from(i).ok().and_then(|i| h2.classes.get_mut(i))
                    {
                        *slot = class;
                    }
                }
                SVC_UPDATEFRAGS => {
                    let i = r.byte();
                    let frags = r.short();
                    self.score_mut(i)?.frags = frags;
                }
                SVC_UPDATE_KINGOFHILL => h2.king_of_hill = r.short().wrapping_sub(1),
                SVC_UPDATECOLORS => {
                    let i = r.byte();
                    let colors = r.byte();
                    self.score_mut(i)?.colors = colors;
                }
                SVC_PARTICLE => {
                    let org = r.coords();
                    let dir = [r.char(), r.char(), r.char()]
                        .map(|c| double_to_float(f64::from(c) * PARTICLE_DIRECTION_STEP));
                    let msgcount = r.byte();
                    // The colour is read; Hexen II's R_RunParticleEffect does not use it.
                    r.byte();
                    let count = if msgcount == PARTICLE_EXPLOSION_MARKER {
                        EXPLOSION_PARTICLES
                    } else {
                        msgcount
                    };
                    h2.particles
                        .run_effect(rand, self.clock.time, org, Vec3::from(dir), count);
                }
                SVC_PARTICLE2 => {
                    let origin = r.coords();
                    let min = [r.float(), r.float(), r.float()];
                    let max = [r.float(), r.float(), r.float()];
                    let color = r.short();
                    let count = r.byte();
                    let effect = r.byte();
                    h2.particles.run_effect2(
                        rand,
                        (self.clock.time, origin),
                        (Vec3::from(min), Vec3::from(max)),
                        (color, effect, count),
                    );
                }
                SVC_PARTICLE3 => {
                    let origin = r.coords();
                    let size = [r.byte(), r.byte(), r.byte()].map(int_to_float);
                    let color = r.short();
                    let count = r.byte();
                    let effect = r.byte();
                    h2.particles.run_effect3(
                        rand,
                        (self.clock.time, origin),
                        Vec3::from(size),
                        (color, effect, count),
                    );
                }
                SVC_PARTICLE4 => {
                    let origin = r.coords();
                    let radius = int_to_float(r.byte());
                    let color = r.short();
                    let count = r.byte();
                    let effect = r.byte();
                    h2.particles.run_effect4(
                        rand,
                        (self.clock.time, origin),
                        radius,
                        (color, effect, count),
                    );
                }
                SVC_SPAWNBASELINE => {
                    let i = r.short();
                    let n = self.h2_entity_num(h2, i)?;
                    let (baseline, looks) = r.hexen2_baseline();
                    if let Some(entity) = self.entities.get_mut(n) {
                        entity.baseline = baseline;
                    }
                    if let Some(slot) = h2.entities.get_mut(n) {
                        slot.baseline = looks;
                    }
                }
                SVC_SPAWNSTATIC => self.parse_static_hexen2(h2, &mut r)?,
                SVC_RAINEFFECT => {
                    let origin = r.coords();
                    let size = r.coords();
                    let x_dir = float_to_int(r.angle());
                    let y_dir = float_to_int(r.angle());
                    let color = r.short();
                    let count = r.short();
                    h2.particles
                        .rain(
                            rand,
                            (self.clock.time, origin, size),
                            (x_dir, y_dir),
                            color,
                            count,
                        )
                        .map_err(ParseError::Particle)?;
                }
                SVC_TEMP_ENTITY => self.temp_entity_hexen2(h2, &mut r, rand, events)?,
                SVC_SETPAUSE => {
                    self.level.paused = r.byte() != 0;
                    events.push(Event::Pause(self.level.paused));
                }
                SVC_SIGNONNUM => {
                    let i = r.byte();
                    if i <= self.signon {
                        return Err(ParseError::Signon(i, self.signon));
                    }
                    self.signon = i;
                    events.push(Event::Signon(i));
                }
                SVC_KILLEDMONSTER => {
                    self.player.stats[stat::MONSTERS] =
                        self.player.stats[stat::MONSTERS].wrapping_add(1);
                }
                SVC_FOUNDSECRET => {
                    self.player.stats[stat::SECRETS] =
                        self.player.stats[stat::SECRETS].wrapping_add(1);
                }
                SVC_UPDATESTAT => {
                    let i = r.byte();
                    let value = r.long();
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.player.stats.get_mut(i))
                        .ok_or(ParseError::Stat(i))?;
                    *slot = value;
                }
                SVC_SPAWNSTATICSOUND => {
                    let origin = r.coords();
                    let sound = if h2.protocol == PROTOCOL_RAVEN_111 {
                        r.byte()
                    } else {
                        r.short()
                    };
                    let volume = r.byte();
                    let attenuation = r.byte();
                    events.push(Event::StaticSound {
                        origin,
                        sound: usize::try_from(sound).unwrap_or(0),
                        volume,
                        attenuation,
                    });
                }
                SVC_CDTRACK => {
                    self.level.cdtrack = (r.byte(), r.byte());
                    events.push(Event::CdTrack {
                        track: self.level.cdtrack.0,
                        loop_track: self.level.cdtrack.1,
                    });
                }
                SVC_MIDI_NAME => {
                    let mut name = r.string();
                    name.truncate(MIDI_NAME.saturating_sub(1));
                    h2.midi_name.clone_from(&name);
                    events.push(Event::Music(name));
                }
                SVC_INTERMISSION => {
                    self.level.intermission = h2.setup_intermission(r.byte())?;
                    self.level.completed_time = self.clock.time;
                }
                SVC_SET_VIEW_FLAGS => h2.view_drawflags |= r.byte_u8(),
                SVC_CLEAR_VIEW_FLAGS => h2.view_drawflags &= !r.byte_u8(),
                SVC_START_EFFECT => {
                    if let Some(index) = h2.read_effect(&mut r)? {
                        self.start_effect(h2, index, rand)?;
                    }
                }
                // H2-21.6: `CL_EndEffect`.
                SVC_END_EFFECT => {
                    let index = usize::try_from(r.byte()).unwrap_or(usize::MAX);
                    h2.free_effect(EffectSlot::new(index));
                }
                SVC_PLAQUE => {
                    let index = r.short();
                    h2.plaque = usize::try_from(index)
                        .ok()
                        .and_then(|i| i.checked_sub(1))
                        .map(StringLine::new);
                }
                SVC_PARTICLE_EXPLOSION => {
                    let origin = r.coords();
                    let color = r.short();
                    let radius = r.short();
                    let counter = r.short();
                    h2.particles
                        .colored_explosion(rand, (self.clock.time, origin), color, radius, counter)
                        .map_err(ParseError::Particle)?;
                }
                SVC_SET_VIEW_TINT => h2.view_colorshade = r.byte_u8(),
                SVC_REFERENCE => {
                    h2.read_reference(&mut r);
                    for slot in h2.entities.iter_mut().skip(1) {
                        slot.flags &= !BE_ON;
                    }
                    for (index, modelindex) in h2.base_entities() {
                        let n = self.h2_entity_num(h2, index)?;
                        if let Some(entity) = self.entities.get_mut(n) {
                            entity.model = usize::try_from(modelindex).unwrap_or(0);
                        }
                        if let Some(slot) = h2.entities.get_mut(n) {
                            slot.flags |= BE_ON;
                        }
                    }
                }
                SVC_CLEAR_EDICTS => {
                    for k in h2.read_clear_edicts(&mut r) {
                        let n = self.h2_entity_num(h2, k)?;
                        if let Some(slot) = h2.entities.get_mut(n) {
                            slot.flags &= !BE_ON;
                        }
                    }
                }
                SVC_UPDATE_INV => h2.read_inventory(&mut r),
                SVC_MOD_NAME => {
                    drop(r.string());
                }
                // FTE has the number for a message of its own (FTEBI-26.4).
                SVC_SKYBOX if self.fteqw.is_none() => {
                    drop(r.string());
                }
                other => {
                    if let Some(moved) =
                        self.read_fteqw(other, &mut r, (&mut *models, &mut *rand), events)?
                    {
                        h2.follow_model(moved);
                    }
                }
            }
        }
    }

    /// `CL_ParseServerInfo` (H2-18.2): the client cleared; a protocol other than 18 to 20, or a
    /// count of clients outside 1 to 16, printed and the rest of the serverinfo not read; the
    /// king of the hill after a deathmatch's game type under a protocol above 18; the level and
    /// the precaches, at most 511 of each.
    fn parse_serverinfo_hexen2(
        &mut self,
        h2: &mut Hexen2,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.clear_state();
        *h2 = h2.cleared();
        let protocol = r.long();
        h2.protocol = protocol;
        if !(PROTOCOL_RAVEN_111..=PROTOCOL_UQE_113).contains(&protocol) {
            events.push(Event::Print(
                format!(
                    "\nServer returned version {protocol}, not {PROTOCOL_RAVEN_112} or \
                     {PROTOCOL_UQE_113}\n"
                )
                .into_bytes(),
            ));
            return Ok(());
        }
        let maxclients = r.byte();
        let Some(count) = usize::try_from(maxclients)
            .ok()
            .filter(|&n| (1..=CLIENT_MAX_SCOREBOARD).contains(&n))
        else {
            events.push(Event::Print(
                format!("Bad maxclients ({maxclients}) from server\n").into_bytes(),
            ));
            return Ok(());
        };
        self.level.maxclients = count;
        self.level.scores = vec![Score::default(); count];
        h2.classes = vec![0; count];
        self.level.gametype = r.byte();
        if self.level.gametype == GAME_DEATHMATCH && protocol > PROTOCOL_RAVEN_111 {
            h2.king_of_hill = r.short();
        }
        self.level.name = r.string();
        self.print_level(events);
        let Some(model_names) = r.precache_names(H2_MAX_MODELS) else {
            events.push(Event::Print(
                b"Server sent too many model precaches\n".to_vec(),
            ));
            return Ok(());
        };
        let Some(sound_names) = r.precache_names(H2_MAX_SOUNDS) else {
            events.push(Event::Print(
                b"Server sent too many sound precaches\n".to_vec(),
            ));
            return Ok(());
        };
        self.load_precaches(models, model_names, sound_names, events)?;
        // "`cl_entities[0].model = cl.worldmodel = cl.model_precache[1];`"
        self.level.leafs = self
            .level
            .model_names
            .get(1)
            .and_then(|world| models.leafs(world));
        self.load_client_models(H2_CLIENT_MODELS, models);
        self.load_effect_models(models);
        h2.slot_mut(0);
        Ok(())
    }

    /// `CL_ParseClientdata (bits)` (H2-18.4): each field only when its bit is set, the rest
    /// left as they were; the items the stale loop counter, 3, which flashes bits 0 and 1
    /// once; the weapon a short.
    fn parse_clientdata_hexen2(&mut self, h2: &mut Hexen2, r: &mut Reader<'_>, bits: i32) {
        if bits & SU_VIEWHEIGHT != 0 {
            self.player.viewheight = int_to_float(r.char());
        }
        if bits & SU_IDEALPITCH != 0 {
            self.player.idealpitch = int_to_float(r.char());
        }
        if bits & SU_IDEALROLL != 0 {
            h2.idealroll = int_to_float(r.char());
        }
        self.player.mvelocity[1] = self.player.mvelocity[0];
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            if bits & (SU_PUNCH1 << i) != 0
                && let Some(p) = self.player.punchangle.get_mut(i)
            {
                *p = int_to_float(r.char());
            }
            if bits & (SU_VELOCITY1 << i) != 0 {
                self.player.mvelocity[0][axis] = int_to_float(r.char().wrapping_mul(VELOCITY_STEP));
            }
        }
        let items = STALE_ITEMS;
        if self.player.items != items {
            for (j, gettime) in self.player.item_gettime.iter_mut().enumerate() {
                let bit = 1_i32.wrapping_shl(u32::try_from(j).unwrap_or(0));
                if items & bit != 0 && self.player.items & bit == 0 {
                    *gettime = self.clock.time;
                }
            }
            self.player.items = items;
        }
        self.player.onground = if bits & SU_ONGROUND != 0 {
            Footing::OnGround
        } else {
            Footing::InAir
        };
        self.player.inwater = bits & SU_INWATER != 0;
        if bits & SU_WEAPONFRAME != 0 {
            self.player.stats[stat::WEAPONFRAME] = r.byte();
        }
        if bits & SU_ARMOR != 0 {
            self.player.stats[stat::ARMOR] = r.byte();
        }
        if bits & SU_WEAPON != 0 {
            self.player.stats[stat::WEAPON] = r.short();
        }
    }

    /// `CL_ParseStatic` (H2-18.5): at most 256, each read as a baseline and drawn as it.
    fn parse_static_hexen2(
        &mut self,
        h2: &mut Hexen2,
        r: &mut Reader<'_>,
    ) -> Result<(), ParseError> {
        if self.statics.len() >= self.limits.statics {
            return Err(ParseError::TooManyStatics);
        }
        let (baseline, looks) = r.hexen2_baseline();
        let mut ent = Entity::new();
        ent.baseline = baseline;
        ent.model = baseline.modelindex;
        ent.frame = baseline.frame;
        ent.colormap = 0;
        ent.skin = baseline.skin;
        ent.effects = baseline.effects;
        ent.origin = baseline.origin;
        ent.angles = baseline.angles;
        self.statics.push(ent);
        h2.statics.push(looks);
        self.level.efrags = None;
        Ok(())
    }

    /// `CL_ParseStartSoundPacket` (H2-18.6): the sound a byte, plus 256 with `SND_OVERFLOW`;
    /// one with `SND_OVERFLOW2` is not played and its position not read.
    fn parse_sound_hexen2(&mut self, r: &mut Reader<'_>) -> Result<Option<SoundStart>, ParseError> {
        let field_mask = r.byte();
        let volume = if field_mask & SND_VOLUME != 0 {
            r.byte()
        } else {
            SND_PACKET_VOLUME
        };
        let attenuation = if field_mask & SND_ATTENUATION != 0 {
            double_to_float(f64::from(r.byte()) / SOUND_ATTENUATION_STEP)
        } else {
            SND_PACKET_ATTENUATION
        };
        let channel = r.short();
        let mut sound_num = r.byte();
        if field_mask & SND_OVERFLOW != 0 {
            sound_num = sound_num.wrapping_add(MAX_SOUNDS_OLD);
        }
        if field_mask & SND_OVERFLOW2 != 0 {
            let sound_num = sound_num.wrapping_add(MAX_SOUNDS_H2MP);
            self.counts.warnings.push(
                format!("CL_ParseStartSoundPacket: field_mask & SND_OVERFLOW2 ({sound_num})\n")
                    .into_bytes(),
            );
            return Ok(None);
        }
        let entity = channel >> SOUND_CHANNEL_SHIFT;
        if usize::try_from(entity).is_ok_and(|e| e > CLIENT_MAX_EDICTS) {
            return Err(ParseError::SoundEntity(entity));
        }
        let origin = r.coords();
        Ok(Some(SoundStart {
            entity: SoundEntity::new(entity),
            channel: channel & SOUND_CHANNEL_MASK,
            sound: SoundRef::Index(usize::try_from(sound_num).unwrap_or(0)),
            origin,
            volume: double_to_float(f64::from(volume) / SOUND_VOLUME_FULL),
            attenuation,
            playing: Playing::default(),
        }))
    }
}
