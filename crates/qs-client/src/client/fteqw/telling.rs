// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_ParsePrint, CL_ParseStuffCmd, CL_ProcessUserInfo
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/view.c, V_ParseDamage
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_screen.c, SCR_CenterPrint

//! What the client's program hears of the server's messages before the client does what they say
//! (FTENET-14). A program that takes one keeps the client from doing it.

use std::borrow::Cow;

use qc_edict::EdictNumber;
use qc_vm::convert::int_to_float;
use qs_sim::client_program::{ClientSound, Effect, Event as Told, Move, ServerSound, Turn};
use qs_sim::quakeworld_client::MoveCmd;
use qs_units::Vec3;

use super::Shower;
use crate::client::Client;
use crate::client::event::{Event, SoundRef, SoundStart};
use crate::models::{Models, ProgramStart};
use crate::view::{Dialect, Hit};

/// `PRINT_HIGH` and `PRINT_CHAT`.
const PRINT_HIGH: i32 = 2;
const PRINT_CHAT: i32 = 3;
/// What a line of chat starts with, and what it may start with in Quake.
const CHAT_MARK: u8 = 1;
const OTHER_CHAT_MARK: u8 = 2;
/// The commands of a server that FTEQW's client sees to before its program hears of them.
const CLIENTS_OWN: [&[u8]; 9] = [
    b"fullserverinfo ",
    b"//fullserverinfo ",
    b"//svi ",
    b"//ls ",
    b"cl_fullpitch ",
    b"pq_fullpitch ",
    b"//paknames ",
    b"//paks ",
    b"//vwep ",
];
/// The place of the only player that this client has.
const SEAT: usize = 0;

/// The names of the level that a client's program starts with, the lists' first names empty.
#[derive(Clone, Copy, Debug)]
pub struct LevelNames<'c> {
    /// What the level is called.
    pub level: &'c [u8],
    pub models: &'c [String],
    pub sounds: &'c [String],
    pub effects: &'c [Vec<u8>],
}

impl Client {
    /// The names of the level, once FTEQW's server has told them.
    #[must_use]
    pub fn level_names(&self) -> Option<LevelNames<'_>> {
        let fteqw = self.fteqw.as_deref()?;
        Some(LevelNames {
            level: &self.level.name,
            models: &self.level.model_names,
            sounds: &fteqw.sounds,
            effects: fteqw.reader.effect_names(),
        })
    }

    /// Starts the client's program, and tells the server whether there is one to send entities to.
    pub(in crate::client) fn start_program(
        &self,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        if self.fteqw.is_none() {
            return;
        }
        let command = match models.start_program(self) {
            ProgramStart::Runs => &b"enablecsqc"[..],
            ProgramStart::Missing => b"disablecsqc",
        };
        events.push(Event::ServerCommand(command.to_vec()));
    }

    /// Has the client's program change `cmd`, the move of number `sequence`.
    pub(in crate::client) fn program_changes_move(
        &self,
        sequence: u32,
        cmd: &mut MoveCmd,
        models: &mut dyn Models,
    ) {
        if self.fteqw.is_none() {
            return;
        }
        let asked = Move::of_sent(sequence.cast_signed(), cmd);
        let changed = models.program_moves(self, asked);
        if changed != asked {
            changed.change_sent(cmd);
        }
    }

    /// Tells the client's program of `event`: whether the program has seen to it.
    pub(in crate::client) fn tell_program(&self, event: Told<'_>, models: &mut dyn Models) -> bool {
        self.fteqw.is_some() && models.program_takes(self, event)
    }

    /// The server prints `text`, which QuakeWorld's gives a `level`.
    pub(in crate::client) fn hear_print(
        &self,
        text: Vec<u8>,
        level: Option<i32>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        let (heard, level) = match (level, text.as_slice()) {
            (Some(level), _) => (Cow::Borrowed(&text), level),
            (None, [CHAT_MARK | OTHER_CHAT_MARK, rest @ ..]) => {
                let mut chat = vec![CHAT_MARK];
                chat.extend_from_slice(rest);
                (Cow::Owned(chat), PRINT_CHAT)
            }
            (None, _) => (Cow::Borrowed(&text), PRINT_HIGH),
        };
        let told = Told::Print {
            text: &heard,
            level,
        };
        if !self.tell_program(told, models) {
            events.push(Event::Print(text));
        }
    }

    pub(in crate::client) fn hear_centre_print(
        &self,
        text: Vec<u8>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        let told = Told::Centre {
            seat: SEAT,
            text: &text,
        };
        if !self.tell_program(told, models) {
            events.push(Event::CenterPrint(text));
        }
    }

    /// The server turns the player's view to `angles`.
    pub(in crate::client) fn hear_angles(&mut self, angles: [f32; 3], models: &mut dyn Models) {
        let told = Told::Angles {
            seat: SEAT,
            angles,
            turn: Turn::To,
        };
        if !self.tell_program(told, models) {
            self.player.viewangles = angles;
        }
    }

    /// The player is hit. The face of the status bar shows it whatever the program does.
    pub(in crate::client) fn hear_damage(
        &mut self,
        hit: &Hit,
        dialect: Dialect,
        models: &mut dyn Models,
    ) {
        let told = Told::Damage {
            seat: SEAT,
            saved: int_to_float(hit.armor),
            taken: int_to_float(hit.blood),
            from: hit.from,
        };
        self.view.count_damage(self.clock.time, hit);
        if !self.tell_program(told, models) {
            self.view.feel_damage(hit, dialect, &self.settings.view);
        }
    }

    /// The server starts a sound as its game's own protocol says it.
    pub(in crate::client) fn hear_sound(
        &self,
        sound: SoundStart,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        let names = self.fteqw.as_deref().map(|fteqw| fteqw.sounds.as_slice());
        let name = match &sound.sound {
            SoundRef::Index(number) => names.and_then(|names| names.get(*number)),
            SoundRef::Name(_) => None,
        };
        let taken = name.zip(EdictNumber::from_i32(sound.entity.get()));
        let taken = taken.is_some_and(|(name, entity)| {
            let told = Told::Sound(ServerSound {
                entity,
                channel: sound.channel,
                name: name.as_bytes(),
                place: sound.origin,
                volume: sound.volume,
                attenuation: sound.attenuation,
                pitch: 1.0,
                starts_at: 0.0,
                flags: 0,
            });
            self.tell_program(told, models)
        });
        if !taken {
            events.push(Event::Sound(sound));
        }
    }

    /// The same, as FTEQW's own message says it.
    pub(super) fn hear_fteqw_sound(
        &self,
        sound: ClientSound,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        let told = Told::Sound(ServerSound {
            entity: sound.entity,
            channel: sound.channel,
            name: &sound.name,
            place: sound.place.unwrap_or(Vec3::ZERO),
            volume: sound.volume,
            attenuation: sound.attenuation,
            pitch: sound.rate,
            starts_at: sound.offset,
            flags: sound.flags.cast_unsigned(),
        });
        if !self.tell_program(told, models) {
            let sound = Box::new(Effect::Sound(sound));
            events.push(Event::Effect(Shower::Server, sound));
        }
    }

    /// The commands of `text` that the program leaves to the client. The program hears each whole
    /// line, but for those that FTEQW's client sees to itself.
    pub(in crate::client) fn left_by_program<'t>(
        &self,
        text: &'t [u8],
        models: &mut dyn Models,
    ) -> Cow<'t, [u8]> {
        if self.fteqw.is_none() {
            return Cow::Borrowed(text);
        }
        let mut left = Vec::with_capacity(text.len());
        for whole in text.split_inclusive(|byte| *byte == b'\n') {
            let line = whole.strip_suffix(b"\n");
            let line = line.filter(|line| !CLIENTS_OWN.iter().any(|own| line.starts_with(own)));
            let told = line.map(|line| Told::Stuffed { seat: SEAT, line });
            if !told.is_some_and(|told| self.tell_program(told, models)) {
                left.extend_from_slice(whole);
            }
        }
        Cow::Owned(left)
    }

    /// The player at `place` has another name, other colours, or another of the words that tell of
    /// a player.
    pub(in crate::client) fn hear_player_change(&self, place: usize, models: &mut dyn Models) {
        self.tell_program(Told::PlayerChanged(place), models);
    }

    /// The server has other words that tell of itself.
    pub(in crate::client) fn hear_server_change(&self, models: &mut dyn Models) {
        self.tell_program(Told::ServerChanged, models);
    }
}
