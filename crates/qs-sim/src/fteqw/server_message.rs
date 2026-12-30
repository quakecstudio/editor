// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2011 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CLNQ_ParseStartSoundPacket, CL_ParseStaticSound, CL_ParsePrecache, CL_ParsePortalState, CLQW_ParseServerMessage
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_ParseTEnt_Sized, CLNQ_ParseParticleEffect, CL_ParseEffect, CL_ParseParticleEffect2, CL_ParseParticleEffect3, CL_ParseParticleEffect4, CL_ParseTrailParticles, CL_ParsePointParticles
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_screen.c, SCR_ShowPic_Create, SCR_ShowPic_Hide, SCR_ShowPic_Move, SCR_ShowPic_Update
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_ParseGamePacket

//! What a client reads of the messages that FTEQW's server adds to those of a game (FTENET-7).

mod custom;
mod recorded;
mod tents;

pub use self::recorded::{LONGEST_MESSAGE, Recorded};

use core::fmt;

use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::convert::int_to_float;
use qs_units::Vec3;

use self::custom::CustomEffects;
use self::tents::Tents;
pub use self::tents::{EffectSettings, ExplosionSprite};
use super::ModelIndex;
use super::brushes::{BrushChange, SVC_BRUSH_EDIT};
use super::client_program::{
    Burst, ClientSound, Effect, Length, LightStyle, ModelEffect, Packet, PlainParticles,
    PlainTrail, Scatter, Spread, Trail,
};
use super::commands::{PORTAL_SHORTS, SVC_SETPORTALSTATE};
use super::deltas::{SVC_UPDATE_ENTITIES, SentEntities, UpdateError};
use super::effects::{
    QUAKE_FORM, SVC_EFFECT, SVC_EFFECT2, SVC_PARTICLE2, SVC_PARTICLE3, SVC_PARTICLE4,
    SVC_POINT_PARTICLES, SVC_POINT_PARTICLES1, SVC_TRAIL_PARTICLES,
};
use super::lights::{COLOR_BITS, SVC_COLORED_STYLE, TINT_SCALE, TINTED, WIDE};
use super::pics::{SVC_CHANGE_PICTURE, SVC_HIDE_PICTURE, SVC_MOVE_PICTURE, SVC_SHOW_PICTURE};
use super::precaching::{PRECACHE_PARTICLE, PRECACHE_SOUND, SVC_PRECACHE};
use super::program_entities::{SVC_PROGRAM_ENTITIES, SVC_PROGRAM_ENTITIES_SIZED};
use super::sending::{SVC_CGAME_PACKET, SVC_CGAME_PACKET_SIZED, SVC_TEMP_ENTITY_SIZED};
use super::sent::SentEntity;
use super::sounds::{SVC_SOUND_EXTENDED, SVC_STATIC_SOUND_EXTENDED};
use super::states::static_command;
use super::stats::{SVC_STAT_FLOAT, SVC_STAT_TEXT, SVC_WHOLE};
use super::tents::SVC_CUSTOM_EFFECT;
use crate::messages::{ATTENUATION_SCALE, VOLUME_SCALE};
use crate::protocol::{SVC_PARTICLE, SVC_SOUND, SVC_TEMP_ENTITY};
use crate::reading::Reader;

/// `MAX_PRECACHE_MODELS`, `MAX_PRECACHE_SOUNDS` and `MAX_SSPARTICLESPRE`.
const MOST_MODELS: usize = 16384;
const MOST_SOUNDS: usize = 4096;
const MOST_EFFECTS: usize = 1024;
/// The bits of what a server precaches that say what kind of thing it is.
const PRECACHE_KIND: u16 = PRECACHE_SOUND | PRECACHE_PARTICLE;
const PRECACHE_MODEL: u16 = 0;
/// `MAX_EDICTS`, less one: no entity's number is higher.
const LAST_ENTITY: usize = (1 << 22) - 1;
/// A burst of this many particles is an explosion instead.
const EXPLODES: i32 = 255;
/// How a direction is divided in `svc_particle`.
const DIRECTION_SCALE: f32 = 16.0;

/// Why a client cannot go on with a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageError {
    TempEntity(i32),
    Update(UpdateError),
    CustomEffect,
    StaticSound(i32),
    Brush,
    BrushCommand(i32),
    SoundEntity(EdictNumber),
    SoundNumber(usize),
    /// There is no client program to read what the server's program has for it.
    NoProgram,
    /// The client program has no function for the server's messages: the byte that they start with.
    NoEvents(i32),
    PastTheEnd,
}

impl fmt::Display for MessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TempEntity(kind) => write!(f, "CL_ParseTEnt: bad type - {kind}"),
            Self::Update(error) => error.fmt(f),
            Self::CustomEffect => write!(f, "Custom temp type 255 isn't valid"),
            Self::StaticSound(flags) => {
                write!(f, "CL_ParseStaticSound: unsupported flags & {flags:x}")
            }
            Self::Brush => write!(f, "CL_Parse_BrushEdit: unparsable brush/patch"),
            Self::BrushCommand(command) => {
                write!(f, "CL_Parse_BrushEdit: unknown command {command}")
            }
            Self::SoundEntity(entity) => {
                write!(f, "CL_ParseStartSoundPacket: ent = {}", entity.index())
            }
            Self::SoundNumber(number) => write!(f, "CL_ParseStartSoundPacket: sndidx = {number}"),
            Self::NoProgram => write!(
                f,
                "This server requires CSQC support, but csprogs.dat wasn't loaded."
            ),
            Self::NoEvents(next) => write!(
                f,
                "Loaded CSQC module is unable to parse events (lead byte {next})."
            ),
            Self::PastTheEnd => write!(f, "Bad server message"),
        }
    }
}

impl core::error::Error for MessageError {}

impl From<UpdateError> for MessageError {
    fn from(error: UpdateError) -> Self {
        Self::Update(error)
    }
}

/// The value of a stat, in the form that it was sent.
#[derive(Clone, Debug, PartialEq)]
pub enum StatValue {
    Whole(i32),
    Number(f32),
    Text(Vec<u8>),
}

/// A place on the screen, as `showpic` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// `SL_ORG_*`: which part of the screen it is in.
    pub zone: i32,
    pub x: i32,
    pub y: i32,
}

/// How the pictures that the server shows change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureChange {
    Show {
        slot: Vec<u8>,
        name: Vec<u8>,
        spot: Spot,
    },
    Hide(Vec<u8>),
    Move {
        slot: Vec<u8>,
        spot: Spot,
    },
    Change {
        slot: Vec<u8>,
        name: Vec<u8>,
    },
}

/// What a message says to a client.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerMessage {
    /// The entities are at new places: [`MessageReader::entities`].
    Entities,
    /// An entity that stays as it is.
    Static(Box<SentEntity>),
    Stat {
        stat: usize,
        value: StatValue,
    },
    /// A sound of the server's entity, or the end of one when it has no name.
    Sound(ClientSound),
    Effect(Effect),
    Picture(PictureChange),
    /// A model or a sound has a number from now on.
    Model {
        model: ModelIndex,
        name: Vec<u8>,
    },
    SoundName {
        number: usize,
        name: Vec<u8>,
    },
    /// The effect that the server's program calls by a number.
    EffectName {
        number: usize,
        name: Vec<u8>,
    },
    Brushes {
        model: ModelIndex,
        change: BrushChange,
    },
    Print(Vec<u8>),
}

/// What the client's program makes of a part of a message that is its to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramRead {
    /// It has read the part.
    Taken,
    /// There is no program.
    NoProgram,
    /// The program has no function for such a part, or has left it to the engine.
    Declined,
}

/// What a message is read with.
pub struct MessageContext<'c> {
    pub game: Game,
    /// The names that the server has given its models and sounds, by their numbers.
    pub models: &'c [String],
    pub sounds: &'c [String],
    pub settings: &'c EffectSettings,
    /// Where the player hears from; `None` when several play on this screen.
    pub ears: Option<Vec3>,
    /// `r_subdivisions`.
    pub coarseness: f32,
    /// C's `rand`.
    pub rand: &'c mut dyn FnMut() -> i32,
    /// Has the client's program read a part, from where the message is.
    pub program: &'c mut dyn FnMut(&mut Reader<'_>, Packet) -> ProgramRead,
}

/// Reads the messages that FTEQW's server adds, and keeps what later ones build on.
#[derive(Clone, Debug, Default)]
pub struct MessageReader {
    pub entities: SentEntities,
    /// The entities of the message before.
    pub before: SentEntities,
    effect_names: Vec<Vec<u8>>,
    custom: CustomEffects,
}

type Told = Result<Vec<ServerMessage>, MessageError>;

impl MessageReader {
    /// Reads the rest of a message that starts with `command`; `None` when the message is not one
    /// of FTEQW's.
    pub fn read(
        &mut self,
        command: u8,
        message: &mut Reader<'_>,
        context: &mut MessageContext<'_>,
    ) -> Option<Told> {
        let told = self.message(command, message, context)?;
        Some(told.and_then(|told| {
            if message.bad() {
                return Err(MessageError::PastTheEnd);
            }
            Ok(told)
        }))
    }

    /// The names of the server's effects, by their numbers.
    #[must_use]
    pub fn effect_names(&self) -> &[Vec<u8>] {
        &self.effect_names
    }

    /// The effects that the server's program has made to stay, which are shown again and again.
    pub fn staying_effects(&mut self, now: f64, rand: &mut dyn FnMut() -> i32) -> Vec<Effect> {
        self.custom.again(now, rand)
    }

    fn message(
        &mut self,
        command: u8,
        message: &mut Reader<'_>,
        context: &mut MessageContext<'_>,
    ) -> Option<Told> {
        if command == static_command(context.game) {
            return Some(match message.whole_entity() {
                Ok(sent) => Ok(vec![ServerMessage::Static(Box::new(sent))]),
                Err(error) => Err(error.into()),
            });
        }
        Some(match command {
            SVC_UPDATE_ENTITIES => {
                self.before = self.entities.clone();
                let read = self.entities.read(message);
                read.map(|()| vec![ServerMessage::Entities])
                    .map_err(Into::into)
            }
            SVC_WHOLE | SVC_STAT_TEXT | SVC_STAT_FLOAT => Ok(vec![message.stat(command)]),
            SVC_PROGRAM_ENTITIES | SVC_PROGRAM_ENTITIES_SIZED => {
                let length = if command == SVC_PROGRAM_ENTITIES {
                    Length::Unknown
                } else {
                    Length::Given
                };
                context.program_entities(message, length)
            }
            SVC_CGAME_PACKET => context.unsized_event(message),
            SVC_CGAME_PACKET_SIZED => Ok(context.sized_event(message)),
            SVC_TEMP_ENTITY_SIZED => context.sized_temp_entity(message),
            SVC_PRECACHE => Ok(self.precached(message)),
            _ => return self.shown(i32::from(command), message, context),
        })
    }

    /// The messages about what a client shows or plays.
    fn shown(
        &mut self,
        command: i32,
        message: &mut Reader<'_>,
        context: &mut MessageContext<'_>,
    ) -> Option<Told> {
        let effect = |effect: Effect| Ok(vec![ServerMessage::Effect(effect)]);
        Some(match command {
            SVC_TEMP_ENTITY => context.temp_entity(message),
            SVC_CUSTOM_EFFECT => {
                let effects = self.custom.read(message, context.rand);
                effects.map(shown_effects)
            }
            command if Some(command) == sound_command(context.game) => context.sound(message),
            SVC_STATIC_SOUND_EXTENDED => context.static_sound(message),
            SVC_PARTICLE => effect(Effect::Burst(message.plain_burst())),
            SVC_PARTICLE2 | SVC_PARTICLE3 | SVC_PARTICLE4 => {
                effect(Effect::Scatter(message.scatter(command)))
            }
            SVC_EFFECT | SVC_EFFECT2 => effect(Effect::Model(context.sprite(command, message))),
            SVC_TRAIL_PARTICLES => effect(Effect::Trail(self.trail(message))),
            SVC_POINT_PARTICLES | SVC_POINT_PARTICLES1 => {
                let burst = self.burst(command, message, context);
                Ok(shown_effects(
                    burst.map(Effect::Burst).into_iter().collect(),
                ))
            }
            SVC_COLORED_STYLE => effect(Effect::LightStyle(message.light_style())),
            SVC_SETPORTALSTATE => {
                message.skip_portal();
                Ok(Vec::new())
            }
            SVC_SHOW_PICTURE | SVC_HIDE_PICTURE | SVC_MOVE_PICTURE | SVC_CHANGE_PICTURE => {
                Ok(vec![ServerMessage::Picture(message.picture(command))])
            }
            SVC_BRUSH_EDIT => {
                let model = ModelIndex::new(usize::from(message.unsigned_short()));
                let change = BrushChange::read(message, context.coarseness);
                change.map(|change| vec![ServerMessage::Brushes { model, change }])
            }
            _ => return None,
        })
    }

    /// `CL_ParsePrecache`.
    fn precached(&mut self, message: &mut Reader<'_>) -> Vec<ServerMessage> {
        let code = message.unsigned_short();
        let name = message.string();
        let number = usize::from(code & !PRECACHE_KIND);
        let (kind, most) = match code & PRECACHE_KIND {
            PRECACHE_MODEL => ("model", MOST_MODELS),
            PRECACHE_SOUND => ("sound", MOST_SOUNDS),
            PRECACHE_PARTICLE => ("particle", MOST_EFFECTS),
            _ => return Vec::new(),
        };
        if !(1..most).contains(&number) {
            let told = format!("svc_precache: {kind} index {number} outside range 1...{most}\n");
            return vec![ServerMessage::Print(told.into_bytes())];
        }
        vec![match code & PRECACHE_KIND {
            PRECACHE_SOUND => ServerMessage::SoundName { number, name },
            PRECACHE_PARTICLE => {
                if number >= self.effect_names.len() {
                    self.effect_names
                        .resize(number.saturating_add(1), Vec::new());
                }
                if let Some(known) = self.effect_names.get_mut(number) {
                    known.clone_from(&name);
                }
                ServerMessage::EffectName { number, name }
            }
            _ => ServerMessage::Model {
                model: ModelIndex::new(number),
                name,
            },
        }]
    }

    /// `CL_TranslateParticleFromServer`: the name of the effect whose number comes next.
    fn effect_name(&self, message: &mut Reader<'_>) -> Vec<u8> {
        let number = usize::from(message.unsigned_short());
        self.effect_names.get(number).cloned().unwrap_or_default()
    }

    /// `CL_ParseTrailParticles`.
    fn trail(&self, message: &mut Reader<'_>) -> Trail {
        let entity = usize::try_from(message.entity()).unwrap_or(0);
        Trail {
            entity: EdictNumber::new(entity),
            effect: self.effect_name(message),
            start: message.coords(),
            end: message.coords(),
            seconds: 1.0,
            plain: PlainTrail::Blood,
        }
    }

    /// `CL_ParsePointParticles`: nothing when it is too far away.
    fn burst(
        &self,
        command: i32,
        message: &mut Reader<'_>,
        context: &MessageContext<'_>,
    ) -> Option<Burst> {
        const PLAIN: PlainParticles = PlainParticles {
            color: 15,
            count: 15,
        };
        let name = self.effect_name(message);
        let place = message.coords();
        let (direction, count) = if command == SVC_POINT_PARTICLES1 {
            (Vec3::ZERO, 1.0)
        } else {
            let direction = message.coords();
            (direction, f32::from(message.unsigned_short()))
        };
        let settings = context.settings;
        let too_far = context.ears.filter(|_| settings.density_fade > 0.0);
        let too_far = too_far.map_or(0.0, |ears| {
            (place - ears).length() - settings.density_fade_start
        });
        let count = if too_far > 0.0 {
            count - too_far / settings.density_fade
        } else {
            count
        };
        (count >= 0.0).then(|| Burst {
            choices: vec![(name, count)],
            place,
            direction: Some(direction),
            plain: Some(PLAIN),
        })
    }
}

impl MessageContext<'_> {
    fn program_entities(&mut self, message: &mut Reader<'_>, length: Length) -> Told {
        match (self.program)(message, Packet::Entities(length)) {
            ProgramRead::Taken => Ok(Vec::new()),
            ProgramRead::NoProgram | ProgramRead::Declined => Err(MessageError::NoProgram),
        }
    }

    /// `CSQC_ParseGamePacket` of a packet that does not say how long it is.
    fn unsized_event(&mut self, message: &mut Reader<'_>) -> Told {
        let packet = Packet::Event {
            seat: 0,
            length: Length::Unknown,
        };
        match (self.program)(message, packet) {
            ProgramRead::Taken => Ok(Vec::new()),
            ProgramRead::NoProgram => Err(MessageError::NoProgram),
            ProgramRead::Declined => Err(MessageError::NoEvents(message.byte())),
        }
    }

    /// `CSQC_ParseGamePacket` of one that does: a client without a program goes past it.
    fn sized_event(&mut self, message: &mut Reader<'_>) -> Vec<ServerMessage> {
        let packet = Packet::Event {
            seat: 0,
            length: Length::Given,
        };
        match (self.program)(message, packet) {
            ProgramRead::Taken => Vec::new(),
            ProgramRead::NoProgram | ProgramRead::Declined => {
                let length = usize::from(message.unsigned_short());
                message.bytes(length);
                let told = b"Unable to parse gamecode packet\n".to_vec();
                vec![ServerMessage::Print(told)]
            }
        }
    }

    /// `CL_ParseTEnt`, when the client's program leaves the temporary entity to the engine.
    fn temp_entity(&mut self, message: &mut Reader<'_>) -> Told {
        self.temp_entity_of(self.game, message)
    }

    fn temp_entity_of(&mut self, form: Game, message: &mut Reader<'_>) -> Told {
        match (self.program)(message, Packet::TempEntity) {
            ProgramRead::Taken => return Ok(Vec::new()),
            ProgramRead::NoProgram | ProgramRead::Declined => {}
        }
        let mut tents = Tents {
            message,
            settings: self.settings,
            rand: self.rand,
        };
        tents.read(form).map(shown_effects)
    }

    /// `CL_ParseTEnt_Sized`.
    fn sized_temp_entity(&mut self, message: &mut Reader<'_>) -> Told {
        let length = i32::from(message.unsigned_short());
        let form = if length & QUAKE_FORM == 0 {
            self.game
        } else {
            Game::Quake
        };
        let length = usize::try_from(length & !QUAKE_FORM).unwrap_or(0);
        let end = message.at().saturating_add(length);
        let mut told = Vec::new();
        loop {
            told.extend(self.temp_entity_of(form, message)?);
            if message.at() >= end {
                break;
            }
            let next = message.byte();
            if next == SVC_TEMP_ENTITY {
                continue;
            }
            let left = end.saturating_sub(message.at());
            let text = format!(
                "Sized temp_entity data too large (next byte {next}, {left} bytes unread)\n"
            );
            told.push(ServerMessage::Print(text.into_bytes()));
            message.bytes(left);
            break;
        }
        let over = message.at().saturating_sub(end);
        if over > 0 {
            let text = format!(
                "Tempentity size did not match parsed size misread a gamecode packet ({over} bytes too much)\n"
            );
            told.push(ServerMessage::Print(text.into_bytes()));
            *message = message.clone().from(end);
        }
        Ok(told)
    }

    /// `CLNQ_ParseStartSoundPacket`: nothing for a sound that has no name yet.
    fn sound(&self, message: &mut Reader<'_>) -> Told {
        let (number, sound) = message.sound();
        if sound.entity.index() > LAST_ENTITY {
            return Err(MessageError::SoundEntity(sound.entity));
        }
        if number >= MOST_SOUNDS {
            return Err(MessageError::SoundNumber(number));
        }
        let name = match number {
            0 => Some(Vec::new()),
            number => named(self.sounds, number),
        };
        let sound = name.map(|name| ServerMessage::Sound(ClientSound { name, ..sound }));
        Ok(sound.into_iter().collect())
    }

    /// `CL_ParseStaticSound` of `svcfte_spawnstaticsound2`.
    fn static_sound(&self, message: &mut Reader<'_>) -> Told {
        let flags = message.byte();
        if flags & !1 != 0 {
            return Err(MessageError::StaticSound(flags & !1));
        }
        let place = message.coords();
        let number = if flags == 0 {
            usize::from(message.byte_u8())
        } else {
            message.uleb128()
        };
        let volume = int_to_float(message.byte()) / VOLUME_SCALE * self.settings.static_sounds;
        let attenuation = int_to_float(message.byte()) / ATTENUATION_SCALE;
        let name = named(self.sounds, number).filter(|_| volume >= 0.0);
        let effect = name.map(|name| Effect::StaticSound {
            place,
            name,
            volume,
            attenuation,
        });
        Ok(shown_effects(effect.into_iter().collect()))
    }

    /// `CL_ParseEffect`.
    fn sprite(&self, command: i32, message: &mut Reader<'_>) -> ModelEffect {
        let place = message.coords();
        let mut number = || {
            if command == SVC_EFFECT2 {
                message.short()
            } else {
                message.byte()
            }
        };
        let (model, first_frame) = (number(), number());
        let model = usize::try_from(model).unwrap_or(0);
        ModelEffect {
            name: named(self.models, model).unwrap_or_default(),
            place,
            first_frame,
            frames: message.byte(),
            rate: int_to_float(message.byte()),
        }
    }
}

/// The message whose form is `CLNQ_ParseStartSoundPacket`'s: Hexen II's sounds are its own.
const fn sound_command(game: Game) -> Option<i32> {
    match game {
        Game::Quake => Some(SVC_SOUND),
        Game::QuakeWorld => Some(SVC_SOUND_EXTENDED),
        Game::Hexen2 => None,
    }
}

fn named(names: &[String], number: usize) -> Option<Vec<u8>> {
    let name = names.get(number).filter(|name| !name.is_empty())?;
    Some(name.as_bytes().to_vec())
}

fn shown_effects(effects: Vec<Effect>) -> Vec<ServerMessage> {
    effects.into_iter().map(ServerMessage::Effect).collect()
}

impl Reader<'_> {
    fn stat(&mut self, command: u8) -> ServerMessage {
        ServerMessage::Stat {
            stat: usize::from(self.byte_u8()),
            value: match command {
                SVC_STAT_TEXT => StatValue::Text(self.string()),
                SVC_STAT_FLOAT => StatValue::Number(self.float()),
                _ => StatValue::Whole(self.long()),
            },
        }
    }

    /// `CLNQ_ParseParticleEffect`.
    fn plain_burst(&mut self) -> Burst {
        const EXPLOSION: PlainParticles = PlainParticles {
            color: 107,
            count: 1024,
        };
        let place = self.coords();
        let mut part = || int_to_float(self.char()) / DIRECTION_SCALE;
        let direction = Vec3::new(part(), part(), part());
        let (count, color) = (self.byte(), self.byte());
        if count == EXPLODES {
            return Burst::at(place, &[("TE_EXPLOSION", 1.0)], Some(EXPLOSION));
        }
        Burst {
            direction: Some(direction),
            ..Burst::at(place, &[], Some(PlainParticles { color, count }))
        }
    }

    /// `CL_ParseParticleEffect2` to `CL_ParseParticleEffect4`.
    fn scatter(&mut self, command: i32) -> Scatter {
        let place = self.coords();
        let spread = match command {
            SVC_PARTICLE2 => {
                let mut way = || Vec3::new(self.float(), self.float(), self.float());
                Spread::Between([way(), way()])
            }
            SVC_PARTICLE3 => {
                let mut part = || int_to_float(self.byte());
                Spread::Box(Vec3::new(part(), part(), part()))
            }
            _ => Spread::Radius(int_to_float(self.byte())),
        };
        let color = self.short();
        let count = self.byte();
        Scatter {
            place,
            spread,
            color,
            kind: self.byte(),
            count,
        }
    }

    /// `svcfte_lightstylecol`.
    fn light_style(&mut self) -> LightStyle {
        let low = self.byte_u8();
        let bits = self.byte();
        let high = if bits & WIDE == 0 { 0 } else { self.byte_u8() };
        let color = COLOR_BITS.map(|bit| match (bits & bit != 0, bits & TINTED != 0) {
            (false, _) => 0.0,
            (true, false) => 1.0,
            (true, true) => int_to_float(self.short()) / TINT_SCALE,
        });
        LightStyle {
            number: usize::from(u16::from_le_bytes([low, high])),
            color: Vec3::from(color),
            pattern: self.string(),
        }
    }

    /// `CL_ParsePortalState`, which changes nothing: no map of Quake's has areas (FTEBI-39.7).
    fn skip_portal(&mut self) {
        let mode = self.byte();
        let mut part = || {
            if mode & PORTAL_SHORTS == 0 {
                self.byte()
            } else {
                self.short()
            }
        };
        let _the_portal_and_its_areas = [part(), part(), part()];
    }

    /// `SCR_ShowPic_Create`, `SCR_ShowPic_Hide`, `SCR_ShowPic_Move` and `SCR_ShowPic_Update`.
    fn picture(&mut self, command: i32) -> PictureChange {
        match command {
            SVC_SHOW_PICTURE => {
                let zone = self.byte();
                let (slot, name) = (self.string(), self.string());
                let spot = Spot::read(zone, self);
                PictureChange::Show { slot, name, spot }
            }
            SVC_HIDE_PICTURE => PictureChange::Hide(self.string()),
            SVC_MOVE_PICTURE => {
                let slot = self.string();
                let zone = self.byte();
                let spot = Spot::read(zone, self);
                PictureChange::Move { slot, spot }
            }
            _ => PictureChange::Change {
                slot: self.string(),
                name: self.string(),
            },
        }
    }
}

impl Spot {
    fn read(zone: i32, message: &mut Reader<'_>) -> Self {
        Self {
            zone,
            x: message.short(),
            y: message.short(),
        }
    }
}

#[cfg(test)]
mod tests;
