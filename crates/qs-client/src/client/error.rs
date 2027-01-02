// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! Why a message could not be read (CLIENT-1).

use crate::client::UpdateError;
use crate::particles::hexen2::Hexen2ParticleError;

/// Why a message could not be read: id's `Host_Error` and `Sys_Error` texts (CLIENT-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// `CL_ParseServerMessage: Bad server message`: a read ran past the end.
    BadMessage,
    /// QuakeWorld's `Demo message > MAX_MSGLEN` (QW-26.5).
    DemoTooLong,
    /// `CL_ParseServerMessage: Illegible server message`: an unknown command.
    Illegible(i32),
    /// `CL_ParseLocalSound: <n> > MAX_SOUNDS` (RRE-2.2).
    LocalSound(i32),
    /// `Server returned version <n>, not 15 or 666 or 999` (CLIENT-9.2).
    Version(i32),
    /// `CL_ParseStartSoundPacket: <n> > MAX_SOUNDS` (CLIENT-9.7).
    SoundNumber(i32),
    /// `CL_ParseStaticSound: unsupported flags & <n>` of FTE's (FTEBI-26.8).
    StaticSoundFlags(i32),
    /// `Bad maxclients (<n>) from server`.
    MaxClients(i32),
    /// `Server sent too many model precaches` or sound precaches.
    TooManyPrecaches,
    /// `Model <name> not found`.
    ModelNotFound(String),
    /// `CL_EntityNum: <n> is an invalid number`.
    EntityNumber(i32),
    /// `CL_ParseModel: bad modnum`.
    BadModel(i32),
    /// `i >= cl.maxclients`: a colormap past the client slots.
    BadColormap(i32),
    /// `Too many static entities`.
    TooManyStatics,
    /// `CL_ParseStartSoundPacket: ent = <n>`.
    SoundEntity(i32),
    /// `svc_lightstyle > MAX_LIGHTSTYLES`.
    LightStyle(i32),
    /// `svc_updatename > MAX_SCOREBOARD` and its siblings.
    Scoreboard(i32),
    /// `Received signon <n> when at <m>`.
    Signon(i32, i32),
    /// `svc_updatestat: <n> is invalid`.
    Stat(i32),
    /// `CL_ParseTEnt: bad type`.
    TempEntity(i32),
    /// A message of FTE's about the entities that cannot be read (FTENET-1).
    Entities(UpdateError),
    /// `Custom temp type 255 isn't valid` of FTE's (FTENET-8.1).
    CustomEffect,
    /// `CL_ParsePacketEntities: newindex == MAX_PACKET_ENTITIES` (QW-14.12).
    PacketEntities,
    /// A QuakeWorld message read by a client of another game, which has no QuakeWorld state.
    NotQuakeWorld,
    /// The prediction's player move reached a clipnode outside its hull, `Sys_Error`
    /// (QW-14.14).
    Predict(String),
    /// Hexen II's `CL_ParseServerMessage: Server is protocol <n> instead of 19 or 20`
    /// (H2-18.1).
    ServerProtocol(i32),
    /// A Hexen II effect that stops uHexen2 (H2-19.4, H2-19.6).
    Particle(Hexen2ParticleError),
    /// Hexen II's `CL_ParseEffect: bad type` (H2-18.10).
    Effect(i32),
    /// Hexen II's `CL_SetupIntermission: Bad intermission number <n>` (H2-18.9).
    Intermission(i32),
    /// Hexen II's `SB_IntermissionOverlay: Intermission string #<n> not available
    /// (host_string_count: <count>)` (H2-24.5).
    IntermissionString {
        /// `cl.message_index`.
        index: usize,
        /// `host_string_count`.
        count: usize,
    },
}

impl core::fmt::Display for ParseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadMessage => write!(f, "CL_ParseServerMessage: Bad server message"),
            Self::LocalSound(n) => write!(f, "CL_ParseLocalSound: {n} > MAX_SOUNDS"),
            Self::Illegible(cmd) => {
                write!(f, "CL_ParseServerMessage: Illegible server message ({cmd})")
            }
            Self::Version(v) => write!(f, "Server returned version {v}, not 15 or 666 or 999"),
            Self::SoundNumber(n) => write!(f, "CL_ParseStartSoundPacket: {n} > MAX_SOUNDS"),
            Self::StaticSoundFlags(n) => {
                write!(f, "CL_ParseStaticSound: unsupported flags & {n:x}")
            }
            Self::MaxClients(n) => write!(f, "Bad maxclients ({n}) from server"),
            Self::TooManyPrecaches => write!(f, "Server sent too many precaches"),
            Self::ModelNotFound(name) => write!(f, "Model {name} not found"),
            Self::EntityNumber(n) => write!(f, "CL_EntityNum: {n} is an invalid number"),
            Self::BadModel(n) => write!(f, "CL_ParseModel: bad modnum ({n})"),
            Self::BadColormap(n) => write!(f, "i >= cl.maxclients ({n})"),
            Self::TooManyStatics => write!(f, "Too many static entities"),
            Self::DemoTooLong => write!(f, "Demo message > MAX_MSGLEN"),
            Self::SoundEntity(n) => write!(f, "CL_ParseStartSoundPacket: ent = {n}"),
            Self::LightStyle(n) => write!(f, "svc_lightstyle > MAX_LIGHTSTYLES ({n})"),
            Self::Scoreboard(n) => write!(f, "CL_ParseServerMessage: slot {n} > MAX_SCOREBOARD"),
            Self::Signon(n, at) => write!(f, "Received signon {n} when at {at}"),
            Self::Stat(n) => write!(f, "svc_updatestat: {n} is invalid"),
            Self::TempEntity(n) => write!(f, "CL_ParseTEnt: bad type ({n})"),
            Self::Entities(error) => write!(f, "{error}"),
            Self::CustomEffect => write!(f, "Custom temp type 255 isn't valid"),
            Self::PacketEntities => {
                write!(f, "CL_ParsePacketEntities: newindex == MAX_PACKET_ENTITIES")
            }
            Self::NotQuakeWorld => write!(f, "a QuakeWorld message for a client of another game"),
            Self::Predict(why) => write!(f, "{why}"),
            Self::ServerProtocol(v) => write!(
                f,
                "CL_ParseServerMessage: Server is protocol {v} instead of 19 or 20"
            ),
            Self::Particle(error) => write!(f, "{error}"),
            Self::Effect(n) => write!(f, "CL_ParseEffect: bad type ({n})"),
            Self::Intermission(n) => {
                write!(f, "CL_SetupIntermission: Bad intermission number {n}")
            }
            Self::IntermissionString { index, count } => write!(
                f,
                "SB_IntermissionOverlay: Intermission string #{index} not available \
                 (host_string_count: {count})"
            ),
        }
    }
}

impl core::error::Error for ParseError {}
