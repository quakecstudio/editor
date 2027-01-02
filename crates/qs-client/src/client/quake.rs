// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_parse.c, CL_EntityNum, CL_ParseStartSoundPacket, CL_ParseServerInfo, CL_ParseUpdate, CL_ParseBaseline, CL_ParseClientdata, CL_NewTranslation, CL_ParseStatic, CL_ParseStaticSound, CL_ParseServerMessage
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_parse.c, CL_ParseUpdate, CL_ParseLocalSound, CL_ParseServerMessage

//! Quake's messages, `cl_parse.c`: what each `svc_` command changes (CLIENT-1 to CLIENT-4,
//! CLIENT-9).

use qc_edict::SoundEntity;
use qc_vm::convert::{double_to_float, int_to_float};
use qs_sim::GameKind;
use qs_sim::protocol::{
    B_ALPHA, B_LARGEFRAME, B_LARGEMODEL, B_SCALE, EntAlpha, EntScale, FOURTH_SHIFT, HIGH_SHIFT,
    Protocol, ProtocolFlags, ProtocolVersion, SND_LARGEENTITY, SU_AMMO2, SU_ARMOR2, SU_CELLS2,
    SU_EXTEND1, SU_EXTEND2, SU_NAILS2, SU_ROCKETS2, SU_SHELLS2, SU_WEAPON2, SU_WEAPONALPHA,
    SU_WEAPONFRAME2, SVC_SPAWNBASELINE2, SVC_SPAWNSTATIC2, SVC_SPAWNSTATICSOUND2, THIRD_SHIFT,
    U_ALPHA, U_EXTEND1, U_EXTEND2, U_FRAME2, U_LERPFINISH, U_MODEL2, U_SCALE, U_TRANS,
};
use qs_sound::Playing;
use qs_units::{Axis, Vec3};

use crate::client::error::ParseError;
use crate::client::event::{Event, SoundRef, SoundStart};
use crate::client::intermission::{
    INTERMISSION_CUTSCENE, INTERMISSION_FINALE, INTERMISSION_LEVEL_END,
};
use crate::client::limits::CLIENT_MAX_SCOREBOARD;
use crate::client::player::{CLIENT_DEFAULT_VIEWHEIGHT, stat};
use crate::client::scoreboard::Score;
use crate::client::{CLIENT_SIGNONS, Client, ModelIndex};
use crate::devstats::PrecacheWarning;
use crate::entity::{Baseline, Entity};
use crate::message::{
    BYTE_BITS, LOW_BYTE, PARTICLE_DIRECTION_STEP, PARTICLE_EXPLOSION_MARKER, Reader, SHORT_BITS,
    SND_ATTENUATION, SND_LARGESOUND, SND_PACKET_ATTENUATION, SND_PACKET_VOLUME, SND_VOLUME,
    SOUND_ATTENUATION_STEP, SOUND_CHANNEL_MASK, SOUND_CHANNEL_SHIFT, SOUND_VOLUME_FULL, SU_ARMOR,
    SU_IDEALPITCH, SU_INWATER, SU_ONGROUND, SU_PUNCH1, SU_VELOCITY1, SU_VIEWHEIGHT, SU_WEAPON,
    SU_WEAPONFRAME, SVC_ACHIEVEMENT, SVC_CDTRACK, SVC_CENTERPRINT, SVC_CLIENTDATA, SVC_CUTSCENE,
    SVC_DAMAGE, SVC_DISCONNECT, SVC_FINALE, SVC_FOUNDSECRET, SVC_INTERMISSION, SVC_KILLEDMONSTER,
    SVC_LIGHTSTYLE, SVC_LOCALSOUND, SVC_NOP, SVC_PARTICLE, SVC_PRINT, SVC_SELLSCREEN,
    SVC_SERVERINFO, SVC_SETANGLE, SVC_SETPAUSE, SVC_SETVIEW, SVC_SIGNONNUM, SVC_SOUND,
    SVC_SPAWNBASELINE, SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STOPSOUND, SVC_STUFFTEXT,
    SVC_TEMP_ENTITY, SVC_TIME, SVC_UPDATECOLORS, SVC_UPDATEFRAGS, SVC_UPDATENAME, SVC_UPDATESTAT,
    SVC_VERSION, U_ANGLE1, U_ANGLE2, U_ANGLE3, U_COLORMAP, U_EFFECTS, U_FRAME, U_LONGENTITY,
    U_MODEL, U_MOREBITS, U_ORIGIN1, U_ORIGIN2, U_ORIGIN3, U_SIGNAL, U_SIGNAL_BITS, U_SKIN, U_STEP,
    VELOCITY_STEP,
};
use crate::models::{Models, Random};
use crate::particles::EXPLOSION_PARTICLES;
use crate::view::{AXES, Dialect, Footing, Hit};

/// The gap after which an update restarts the animation lerp (CLIENT-7.1).
pub const CLIENT_LERP_RESET_GAP: f32 = 0.2;
/// The divider's middle character, `\36` in `CL_ParseServerInfo`'s `Con_Printf`.
pub(super) const DIVIDER_MIDDLE: u8 = 0x1e;

/// How many middle characters the divider has.
pub(super) const DIVIDER_LENGTH: usize = 35;
/// The byte before the level's name, `Con_Printf ("%c%s\n", 2, str);` in
/// `CL_ParseServerInfo` and QuakeWorld's `CL_ParseServerData`.
pub(super) const CONSOLE_MARK: u8 = 2;

/// Nehahra's first float, 2 when a third, the fullbright value, follows (CLIENT-9.3).
const NEHAHRA_FULLBRIGHT: f32 = 2.0;
/// `rand()&0x7fff`, divided by the same for a random sync base (`CL_ParseUpdate`).
pub(super) const SYNC_RANGE: i32 = 0x7fff;

/// The ammo stats after `STAT_SHELLS`, read in order (`for (i=0 ; i<4 ; i++)`).
const AMMO_STATS: usize = 4;

/// Which form of a baseline a message carries (CLIENT-9.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BaselineForm {
    /// `svc_spawnbaseline` or `svc_spawnstatic`: id's.
    Id,
    /// `svc_spawnbaseline2` or `svc_spawnstatic2`: FitzQuake's, its bits first.
    Fitz,
}

impl BaselineForm {
    /// The form of the server command `cmd`.
    pub(super) const fn of(cmd: i32) -> Self {
        match cmd {
            SVC_SPAWNBASELINE2 | SVC_SPAWNSTATIC2 => Self::Fitz,
            _ => Self::Id,
        }
    }
}

impl Reader<'_> {
    /// `CL_ParseBaseline (ent, version)` (CLIENT-1.3, CLIENT-9.4): a baseline's model, frame,
    /// colormap, skin, origin and angles, with FitzQuake's bits first and its alpha and scale
    /// last in the second form. A model past a list of `models` entries is refused.
    pub(super) fn baseline(
        &mut self,
        form: BaselineForm,
        models: usize,
    ) -> Result<Baseline, ParseError> {
        let bits = match form {
            BaselineForm::Fitz => self.byte(),
            BaselineForm::Id => 0,
        };
        let model = if bits & B_LARGEMODEL != 0 {
            self.short() & SHORT_BITS
        } else {
            self.byte()
        };
        let modelindex = usize::try_from(model)
            .ok()
            .filter(|&m| m < models)
            .ok_or(ParseError::BadModel(model))?;
        let frame = if bits & B_LARGEFRAME != 0 {
            self.short() & SHORT_BITS
        } else {
            self.byte()
        };
        let colormap = self.byte();
        let skin = self.byte();
        let mut origin = [0.0; AXES];
        let mut angles = [0.0; AXES];
        for (o, a) in origin.iter_mut().zip(angles.iter_mut()) {
            *o = self.coord();
            *a = self.angle();
        }
        Ok(Baseline {
            origin: Vec3::from(origin),
            angles,
            modelindex,
            frame,
            colormap,
            skin,
            effects: 0,
            alpha: if bits & B_ALPHA != 0 {
                EntAlpha::from_byte(self.byte_u8())
            } else {
                EntAlpha::DEFAULT
            },
            scale: if bits & B_SCALE != 0 {
                EntScale::from_byte(self.byte_u8())
            } else {
                EntScale::DEFAULT
            },
        })
    }
}

impl Client {
    /// `CL_EntityNum (n)` (CLIENT-1.2).
    pub(super) fn entity_num(&mut self, num: i32) -> Result<usize, ParseError> {
        let n = usize::try_from(num)
            .ok()
            .filter(|&n| n < self.limits.edicts)
            .ok_or(ParseError::EntityNumber(num))?;
        while self.entities.len() <= n {
            self.entities.push(Entity::new());
        }
        Ok(n)
    }

    /// `CL_ParseServerMessage`: one packet's commands (CLIENT-1.4).
    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per server command, in protocol.h's order, reads best whole"
    )]
    pub(super) fn read_message_quake(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.player.onground = Footing::InAir;
        let mut r = Reader::new(bytes).with_protocol(self.protocol);
        let mut stuffed = Vec::new();
        loop {
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if r.done() {
                self.run_stuffed_text(&stuffed, Dialect::Quake, events);
                return Ok(());
            }
            let cmd = r.byte();
            if cmd & U_SIGNAL != 0 {
                self.parse_update(&mut r, cmd & U_SIGNAL_BITS, rand)?;
                continue;
            }
            match cmd {
                SVC_NOP => {}
                SVC_TIME => {
                    self.clock.messages[1] = self.clock.messages[0];
                    self.clock.messages[0] = r.float();
                }
                SVC_CLIENTDATA => {
                    let mut bits = r.short() & SHORT_BITS;
                    // CLIENT-9.6: FitzQuake's third and fourth bytes of bits.
                    if bits & SU_EXTEND1 != 0 {
                        bits |= r.byte() << THIRD_SHIFT;
                    }
                    if bits & SU_EXTEND2 != 0 {
                        bits |= r.byte() << FOURTH_SHIFT;
                    }
                    self.parse_clientdata(&mut r, bits);
                }
                SVC_VERSION => {
                    let v = r.long();
                    let version = ProtocolVersion::from_number(v).ok_or(ParseError::Version(v))?;
                    self.protocol = self.protocol.with_version(version);
                    r.set_protocol(self.protocol);
                }
                SVC_DISCONNECT => {
                    self.run_stuffed_text(&stuffed, Dialect::Quake, events);
                    // `Host_EndGame`'s `CL_Disconnect`: "stop sounds (especially looping!)".
                    events.push(Event::StopAllSounds);
                    events.push(Event::Disconnect);
                    return Ok(());
                }
                SVC_PRINT => events.push(Event::Print(r.string())),
                SVC_CENTERPRINT => events.push(Event::CenterPrint(r.string())),
                // `Cbuf_AddText (MSG_ReadString ());`: the message's stuffed text runs as one
                // buffer once it is read, so a command stuffed in pieces runs whole (CLIENT-1.8).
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
                    let dialect = self.dialect();
                    self.view
                        .damage(self.clock.time, &hit, dialect, &self.settings.view);
                }
                SVC_SERVERINFO => {
                    self.parse_serverinfo(&mut r, models, events)?;
                    r.set_protocol(self.protocol);
                }
                SVC_SETANGLE => {
                    self.player.viewangles = [r.angle(), r.angle(), r.angle()];
                }
                SVC_SETVIEW => {
                    self.level.viewentity = usize::try_from(r.short()).unwrap_or(0);
                }
                SVC_LIGHTSTYLE => {
                    let i = r.byte();
                    self.set_light_style(i, r.string())?;
                }
                SVC_SOUND => {
                    let sound = match self.fteqw {
                        Some(_) => self.read_sound(&mut r)?,
                        None => self.parse_sound(&mut r)?,
                    };
                    events.push(self.started(sound));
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
                    let name = r.string();
                    self.score_mut(i)?.name = name;
                }
                SVC_UPDATEFRAGS => {
                    let i = r.byte();
                    let frags = r.short();
                    self.score_mut(i)?.frags = frags;
                }
                SVC_UPDATECOLORS => {
                    let i = r.byte();
                    let colors = r.byte();
                    self.score_mut(i)?.colors = colors;
                }
                SVC_PARTICLE => self.read_particle(&mut r, rand),
                SVC_SPAWNBASELINE | SVC_SPAWNBASELINE2 => {
                    let i = r.short();
                    let n = self.entity_num(i)?;
                    let baseline = r.baseline(BaselineForm::of(cmd), self.limits.models)?;
                    if let Some(entity) = self.entities.get_mut(n) {
                        entity.baseline = baseline;
                    }
                }
                SVC_SPAWNSTATIC | SVC_SPAWNSTATIC2 => {
                    self.parse_static(&mut r, BaselineForm::of(cmd))?;
                }
                SVC_TEMP_ENTITY => self.parse_temp_entity(&mut r, rand, events)?,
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
                SVC_SPAWNSTATICSOUND | SVC_SPAWNSTATICSOUND2 => {
                    let origin = r.coords();
                    // CLIENT-9.7: `svc_spawnstaticsound2`'s sound is a short.
                    let sound = if cmd == SVC_SPAWNSTATICSOUND2 {
                        r.short() & SHORT_BITS
                    } else {
                        r.byte()
                    };
                    let sound = usize::try_from(sound).unwrap_or(0);
                    let volume = r.byte();
                    let attenuation = r.byte();
                    events.push(Event::StaticSound {
                        origin,
                        sound,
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
                SVC_INTERMISSION => {
                    self.level.intermission = INTERMISSION_LEVEL_END;
                    self.level.completed_time = self.clock.time;
                }
                SVC_FINALE | SVC_CUTSCENE => {
                    self.level.intermission = if cmd == SVC_FINALE {
                        INTERMISSION_FINALE
                    } else {
                        INTERMISSION_CUTSCENE
                    };
                    self.level.completed_time = self.clock.time;
                    events.push(Event::CenterPrint(r.string()));
                }
                SVC_SELLSCREEN => events.push(Event::SellScreen),
                // RRE-2.3: "Ignoring svc_achievement (<id>)".
                SVC_ACHIEVEMENT => drop(r.string()),
                SVC_LOCALSOUND => {
                    let field_mask = r.byte();
                    let sound = if field_mask & SND_LARGESOUND != 0 {
                        r.short()
                    } else {
                        r.byte()
                    };
                    let sound = usize::try_from(sound)
                        .ok()
                        .filter(|&s| s < self.limits.sounds)
                        .ok_or(ParseError::LocalSound(sound))?;
                    events.push(Event::LocalSound(sound));
                }
                // Nothing of this game's holds a model's number that may move.
                other => drop(self.read_fteqw(other, &mut r, (models, rand), events)?),
            }
        }
    }

    /// `CL_ParseServerInfo` (CLIENT-1.1).
    fn parse_serverinfo(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.clear_state();
        let number = r.long();
        let version = ProtocolVersion::from_number(number).ok_or(ParseError::Version(number))?;
        // CLIENT-9.2: 999's flags follow; the others have none.
        let flags = if version.has_flags() {
            ProtocolFlags::from_bits(u32::from_le_bytes(r.long().to_le_bytes()))
        } else {
            ProtocolFlags::NONE
        };
        self.protocol = Protocol::new(version, flags);
        r.set_protocol(self.protocol);
        let maxclients = r.byte();
        self.level.maxclients = usize::try_from(maxclients)
            .ok()
            .filter(|&n| (1..=CLIENT_MAX_SCOREBOARD).contains(&n))
            .ok_or(ParseError::MaxClients(maxclients))?;
        self.level.scores = vec![Score::default(); self.level.maxclients];
        self.level.gametype = r.byte();
        self.level.name = r.string();
        self.print_level(events);
        let model_names = r
            .precache_names(self.limits.models)
            .ok_or(ParseError::TooManyPrecaches)?;
        let sound_names = r
            .precache_names(self.limits.sounds)
            .ok_or(ParseError::TooManyPrecaches)?;
        // CLIENT-8.3: entry 0 is counted.
        for warning in [
            PrecacheWarning::models(model_names.len().saturating_add(1), self.limits.models),
            PrecacheWarning::sounds(sound_names.len().saturating_add(1), self.limits.sounds),
        ]
        .into_iter()
        .flatten()
        {
            match warning {
                PrecacheWarning::Always(text) => events.push(Event::Print(text)),
                PrecacheWarning::Developer(text) => self.counts.warnings.push(text),
            }
        }
        self.load_precaches(models, model_names, sound_names, events)?;
        self.load_effect_models(models);
        Ok(())
    }

    /// `R_ParseParticleEffect` (PART-2.4).
    pub(super) fn read_particle(&mut self, r: &mut Reader<'_>, rand: &mut dyn Random) {
        let org = r.coords();
        let dir = [r.char(), r.char(), r.char()]
            .map(|c| double_to_float(f64::from(c) * PARTICLE_DIRECTION_STEP));
        let msgcount = r.byte();
        let color = r.byte();
        let count = if msgcount == PARTICLE_EXPLOSION_MARKER {
            EXPLOSION_PARTICLES
        } else {
            msgcount
        };
        let time = self.clock.time;
        self.particles
            .run_effect(rand, time, org, Vec3::from(dir), color, count);
    }

    /// CLIENT-1.7: "separate the printfs so the server message can have a color": the divider,
    /// then the level's name after the colour byte 2.
    pub(super) fn print_level(&self, events: &mut Vec<Event>) {
        let mut divider = b"\n\n\x1d".to_vec();
        divider.extend([DIVIDER_MIDDLE; DIVIDER_LENGTH]);
        divider.extend(b"\x1f\n\n");
        events.push(Event::Print(divider));
        let mut name = vec![CONSOLE_MARK];
        name.extend_from_slice(&self.level.name);
        name.push(b'\n');
        events.push(Event::Print(name));
    }

    /// The end of `CL_ParseServerInfo` (CLIENT-1.1): each of `model_names` loaded as model 1
    /// on, the sounds counted, the world made entity 0's model and the new map announced.
    pub(super) fn load_precaches(
        &mut self,
        models: &mut dyn Models,
        model_names: Vec<String>,
        sound_names: Vec<String>,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.level.models = vec![None];
        self.level.model_names = vec![String::new()];
        self.level.model_names.extend(model_names.iter().cloned());
        for name in &model_names {
            let info = models.describe(name);
            let model = ModelIndex::new(self.level.models.len());
            if info.is_none() && !self.misses_model(name, model, events) {
                return Err(ParseError::ModelNotFound(name.clone()));
            }
            self.level.models.push(info);
        }
        // The world is model 1; CL_EntityNum (0) holds it.
        self.entity_num(0)?;
        if let Some(world) = self.entities.first_mut() {
            world.model = 1;
        }
        events.push(Event::NewMap {
            level: self.level.name.clone(),
            models: model_names,
            sounds: sound_names,
        });
        Ok(())
    }

    /// Whether the client goes on without a model that it cannot read, `model` of the list. Id's client stops (CLIENT-1.1). On a server of FTE's only the map does that, and the
    /// console tells of any other (FTEMDL-16.2).
    pub(super) fn misses_model(
        &self,
        name: &str,
        model: ModelIndex,
        events: &mut Vec<Event>,
    ) -> bool {
        let goes_on = self.fteqw.is_some() && model.get() > 1;
        if goes_on {
            let text = format!("^&C0Unable to load {name}\n");
            events.push(Event::Print(text.into_bytes()));
        }
        goes_on
    }

    /// `CL_ParseUpdate (bits)` (CLIENT-2), with the FitzQuake lineage's lerp flags
    /// (CLIENT-7.1) and FitzQuake's fields (CLIENT-9.3).
    #[expect(
        clippy::too_many_lines,
        reason = "CL_ParseUpdate reads its fields in the message's order, which reads best whole"
    )]
    fn parse_update(
        &mut self,
        r: &mut Reader<'_>,
        bits: i32,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        if self.signon == CLIENT_SIGNONS - 1 {
            self.signon = CLIENT_SIGNONS;
        }
        let mut bits = bits;
        if bits & U_MOREBITS != 0 {
            bits |= r.byte() << BYTE_BITS;
        }
        // CLIENT-9.3: FitzQuake's third and fourth bytes of bits.
        let fitz = !r.protocol().is_netquake();
        if fitz {
            if bits & U_EXTEND1 != 0 {
                bits |= r.byte() << THIRD_SHIFT;
            }
            if bits & U_EXTEND2 != 0 {
                bits |= r.byte() << FOURTH_SHIFT;
            }
        }
        let num = if bits & U_LONGENTITY != 0 {
            r.short()
        } else {
            r.byte()
        };
        let n = self.entity_num(num)?;
        let maxclients = self.level.maxclients;
        let mtime = self.clock.messages;
        let Some(ent) = self.entities.get_mut(n) else {
            return Err(ParseError::EntityNumber(num));
        };
        #[expect(
            clippy::float_cmp,
            reason = "spec CLIENT-2.2: a slot whose msgtime is not exactly the previous message's time is forced"
        )]
        let mut forcelink = ent.msgtime != mtime[1];
        if ent.msgtime + CLIENT_LERP_RESET_GAP < mtime[0] {
            ent.lerpflags.reset_anim = true;
        }
        ent.msgtime = mtime[0];
        let mut modnum = if bits & U_MODEL != 0 {
            let modnum = r.byte();
            usize::try_from(modnum)
                .ok()
                .filter(|&m| m < self.limits.models)
                .ok_or(ParseError::BadModel(modnum))?
        } else {
            ent.baseline.modelindex
        };
        ent.frame = if bits & U_FRAME != 0 {
            r.byte()
        } else {
            ent.baseline.frame
        };
        let colormap = if bits & U_COLORMAP != 0 {
            r.byte()
        } else {
            ent.baseline.colormap
        };
        if colormap != 0 && usize::try_from(colormap).unwrap_or(usize::MAX) > maxclients {
            return Err(ParseError::BadColormap(colormap));
        }
        ent.colormap = colormap;
        ent.skin = if bits & U_SKIN != 0 {
            r.byte()
        } else {
            ent.baseline.skin
        };
        ent.effects = if bits & U_EFFECTS != 0 {
            r.byte()
        } else {
            ent.baseline.effects
        };
        ent.msg_origins[1] = ent.msg_origins[0];
        ent.msg_angles[1] = ent.msg_angles[0];
        let mut origin = ent.baseline.origin;
        let mut angles = ent.baseline.angles;
        for (i, (axis, origin_bit, angle_bit)) in [
            (Axis::X, U_ORIGIN1, U_ANGLE1),
            (Axis::Y, U_ORIGIN2, U_ANGLE2),
            (Axis::Z, U_ORIGIN3, U_ANGLE3),
        ]
        .into_iter()
        .enumerate()
        {
            if bits & origin_bit != 0 {
                origin[axis] = r.coord();
            }
            if bits & angle_bit != 0
                && let Some(a) = angles.get_mut(i)
            {
                *a = r.angle();
            }
        }
        ent.msg_origins[0] = origin;
        ent.msg_angles[0] = angles;
        // CLIENT-7.1: U_STEP, id's U_NOLERP, marks a stepping entity and forces it.
        if bits & U_STEP != 0 {
            ent.lerpflags.movestep = true;
            ent.forcelink = true;
        } else {
            ent.lerpflags.movestep = false;
        }
        if fitz {
            // CLIENT-9.3: the alpha, the scale and the high bytes, then LERP_FINISH (CLIENT-9.5).
            ent.alpha = if bits & U_ALPHA != 0 {
                EntAlpha::from_byte(r.byte_u8())
            } else {
                ent.baseline.alpha
            };
            ent.scale = if bits & U_SCALE != 0 {
                EntScale::from_byte(r.byte_u8())
            } else {
                ent.baseline.scale
            };
            if bits & U_FRAME2 != 0 {
                ent.frame = (ent.frame & LOW_BYTE) | (r.byte() << HIGH_SHIFT);
            }
            if bits & U_MODEL2 != 0 {
                let high = usize::try_from(r.byte()).unwrap_or(0) << HIGH_SHIFT;
                modnum = (modnum & usize::from(u8::MAX)) | high;
            }
            ent.lerpflags.finish = (bits & U_LERPFINISH != 0)
                .then(|| ent.msgtime + double_to_float(f64::from(r.byte()) / f64::from(u8::MAX)));
        } else {
            // CLIENT-9.3: "if this bit is set, assume this is PROTOCOL_NEHAHRA".
            ent.alpha = if bits & U_TRANS != 0 {
                let a = r.float();
                let b = r.float();
                #[expect(
                    clippy::float_cmp_const,
                    reason = "spec CLIENT-9.3: Nehahra's third float follows when the first is exactly 2"
                )]
                if a == NEHAHRA_FULLBRIGHT {
                    r.float();
                }
                EntAlpha::encode(b)
            } else {
                ent.baseline.alpha
            };
            ent.scale = ent.baseline.scale;
        }
        let model = self.level.models.get(modnum).and_then(Option::as_ref);
        if modnum != ent.model {
            ent.model = modnum;
            ent.lerpflags.reset_anim = true;
            match model {
                Some(info) => {
                    ent.syncbase = if info.random_sync {
                        double_to_float(f64::from(rand.rand() & SYNC_RANGE) / f64::from(SYNC_RANGE))
                    } else {
                        0.0
                    };
                }
                None => forcelink = true,
            }
        }
        if forcelink {
            ent.msg_origins[1] = ent.msg_origins[0];
            ent.origin = ent.msg_origins[0];
            ent.msg_angles[1] = ent.msg_angles[0];
            ent.angles = ent.msg_angles[0];
            ent.forcelink = true;
        }
        Ok(())
    }

    /// `CL_ParseClientdata (bits)` (CLIENT-3).
    pub(super) fn parse_clientdata(&mut self, r: &mut Reader<'_>, bits: i32) {
        self.player.viewheight = if bits & SU_VIEWHEIGHT != 0 {
            int_to_float(r.char())
        } else {
            CLIENT_DEFAULT_VIEWHEIGHT
        };
        self.player.idealpitch = if bits & SU_IDEALPITCH != 0 {
            int_to_float(r.char())
        } else {
            0.0
        };
        self.player.mvelocity[1] = self.player.mvelocity[0];
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            let punch = if bits & (SU_PUNCH1 << i) != 0 {
                int_to_float(r.char())
            } else {
                0.0
            };
            let velocity = if bits & (SU_VELOCITY1 << i) != 0 {
                int_to_float(r.char().wrapping_mul(VELOCITY_STEP))
            } else {
                0.0
            };
            if let Some(p) = self.player.punchangle.get_mut(i) {
                *p = punch;
            }
            self.player.mvelocity[0][axis] = velocity;
        }
        let items = r.long();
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
        self.player.stats[stat::WEAPONFRAME] = if bits & SU_WEAPONFRAME != 0 {
            r.byte()
        } else {
            0
        };
        self.player.stats[stat::ARMOR] = if bits & SU_ARMOR != 0 { r.byte() } else { 0 };
        self.player.stats[stat::WEAPON] = if bits & SU_WEAPON != 0 { r.byte() } else { 0 };
        self.player.stats[stat::HEALTH] = r.short();
        self.player.stats[stat::AMMO] = r.byte();
        for i in 0..AMMO_STATS {
            let value = r.byte();
            if let Some(slot) = self.player.stats.get_mut(stat::SHELLS.saturating_add(i)) {
                *slot = value;
            }
        }
        let weapon = r.byte();
        self.player.stats[stat::ACTIVEWEAPON] = match self.game.server() {
            GameKind::Standard => weapon,
            GameKind::MissionPack => 1_i32.wrapping_shl(u32::try_from(weapon).unwrap_or(0)),
        };
        // CLIENT-9.6: FitzQuake's high bytes, then the weapon's alpha.
        for (bit, slot) in [
            (SU_WEAPON2, stat::WEAPON),
            (SU_ARMOR2, stat::ARMOR),
            (SU_AMMO2, stat::AMMO),
            (SU_SHELLS2, stat::SHELLS),
            (SU_NAILS2, stat::NAILS),
            (SU_ROCKETS2, stat::ROCKETS),
            (SU_CELLS2, stat::CELLS),
            (SU_WEAPONFRAME2, stat::WEAPONFRAME),
        ] {
            if bits & bit != 0 {
                let high = r.byte() << HIGH_SHIFT;
                if let Some(stat) = self.player.stats.get_mut(slot) {
                    *stat |= high;
                }
            }
        }
        self.drawn.weapon.alpha = if bits & SU_WEAPONALPHA != 0 {
            EntAlpha::from_byte(r.byte_u8())
        } else {
            EntAlpha::DEFAULT
        };
    }

    /// `CL_ParseStatic` (CLIENT-1.3), `svc_spawnstatic2`'s by its bits (CLIENT-9.4).
    pub(super) fn parse_static(
        &mut self,
        r: &mut Reader<'_>,
        form: BaselineForm,
    ) -> Result<(), ParseError> {
        if self.statics.len() >= self.limits.statics {
            return Err(ParseError::TooManyStatics);
        }
        let baseline = r.baseline(form, self.limits.models)?;
        let mut ent = Entity::new();
        ent.baseline = baseline;
        ent.model = baseline.modelindex;
        ent.frame = baseline.frame;
        ent.colormap = 0;
        ent.skin = baseline.skin;
        ent.effects = baseline.effects;
        ent.origin = baseline.origin;
        ent.angles = baseline.angles;
        ent.alpha = baseline.alpha;
        ent.scale = baseline.scale;
        self.statics.push(ent);
        self.level.efrags = None;
        Ok(())
    }

    /// `CL_ParseStartSoundPacket` (CLIENT-4.1).
    fn parse_sound(&self, r: &mut Reader<'_>) -> Result<SoundStart, ParseError> {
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
        // CLIENT-9.7: FitzQuake's large entity and large sound.
        let (ent, channel) = if field_mask & SND_LARGEENTITY != 0 {
            let ent = r.short() & SHORT_BITS;
            (ent, r.byte())
        } else {
            let channel = r.short() & SHORT_BITS;
            (channel >> SOUND_CHANNEL_SHIFT, channel & SOUND_CHANNEL_MASK)
        };
        let sound_num = if field_mask & SND_LARGESOUND != 0 {
            r.short() & SHORT_BITS
        } else {
            r.byte()
        };
        // "if (sound_num >= MAX_SOUNDS)", a signed comparison.
        if usize::try_from(sound_num).is_ok_and(|n| n >= self.limits.sounds) {
            return Err(ParseError::SoundNumber(sound_num));
        }
        if usize::try_from(ent).unwrap_or(usize::MAX) > self.limits.edicts {
            return Err(ParseError::SoundEntity(ent));
        }
        let origin = r.coords();
        Ok(SoundStart {
            entity: SoundEntity::new(ent),
            channel,
            sound: SoundRef::Index(usize::try_from(sound_num).unwrap_or(0)),
            origin,
            volume: double_to_float(f64::from(volume) / SOUND_VOLUME_FULL),
            attenuation,
            playing: Playing::default(),
        })
    }
}
