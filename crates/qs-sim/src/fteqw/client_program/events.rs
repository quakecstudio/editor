// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_KeyPress, CSQC_MousePosition, CSQC_MouseMove, CSQC_JoystickAxis, CSQC_Accelerometer, CSQC_Gyroscope, CSQC_ConsoleLink, CSQC_ConsoleCommand, CSQC_GameCommand_f, CSQC_PlayerInfoChanged, CSQC_ServerInfoChanged, CSQC_ParseTempEntity, CSQC_ParseGamePacket, CSQC_MapEntityEdited, CSQC_Parse_Damage, CSQC_ParsePrint, CSQC_StuffCmd, CSQC_CenterPrint, CSQC_Parse_SetAngles, CSQC_Input_Frame, CSQC_StartSound, CSQC_ParseEntities, CSQC_EntRemove

//! What the engine tells a client's program of as it happens: the player's keys, the messages of
//! the server, and the entities that the server's program sends (CSM-11).

use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::incoming::{Allowed, Incoming, Reading};
use super::side::Flavour;
use super::{Move, ProgramError};
use crate::fteqw::keys::KeyNumber;
use crate::reading::Reader;
use crate::server::ServerCall;

/// The room of `csqc_printbuffer`, less its NUL.
const PRINT_BUFFER: usize = 8191;
/// What the server adds to the number of an entity that goes, and of one whose number has a third
/// byte.
const GOES: u32 = 0x8000;
const HAS_MORE: u32 = 0x4000;
const LOW_BITS: u32 = 0x3fff;
const MORE_SHIFT: u32 = 14;
/// `dpcompat_csqcinputeventtypes`, when no setting says.
const ALL_KINDS: f32 = 999_999.0;
/// What a sound's pitch is in hundredths of.
const PERCENT: f32 = 100.0;

/// What the player did with the devices of the computer, with the device's number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// A key, and the character that it stands for.
    Key {
        going: Going,
        key: KeyNumber,
        character: i32,
        device: u32,
    },
    /// The mouse, in dots of the screen: how far it moved.
    MouseMoved {
        by: [f32; 2],
        device: u32,
    },
    /// The same: where it is.
    MouseAt {
        place: [f32; 2],
        device: u32,
    },
    Stick {
        axis: i32,
        value: f32,
        device: u32,
    },
    Accelerated([f32; 3]),
    Turned([f32; 3]),
}

/// Whether a key goes down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Going {
    Down,
    Up,
}

impl Input {
    /// `CSIE_KEYDOWN` to `CSIE_GYROSCOPE`.
    const fn kind(self) -> i32 {
        const MOUSE_AT: i32 = 3;
        const ACCELERATED: i32 = 4;
        const STICK: i32 = 6;
        const TURNED: i32 = 7;
        match self {
            Self::Key {
                going: Going::Down, ..
            } => 0,
            Self::Key {
                going: Going::Up, ..
            } => 1,
            Self::MouseMoved { .. } => 2,
            Self::MouseAt { .. } => MOUSE_AT,
            Self::Accelerated(_) => ACCELERATED,
            Self::Stick { .. } => STICK,
            Self::Turned(_) => TURNED,
        }
    }
}

/// A sound that the server starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ServerSound<'e> {
    /// The server's number of the entity that it comes from.
    pub entity: EdictNumber,
    pub channel: i32,
    pub name: &'e [u8],
    pub place: Vec3,
    pub volume: f32,
    pub attenuation: f32,
    /// 1 for a sound that is played as fast as it was made.
    pub pitch: f32,
    pub starts_at: f32,
    pub flags: u32,
}

/// Whether the player's view is to be at some angles, or to turn by them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    To,
    By,
}

/// What happens, of which the program is told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event<'e> {
    Input(Input),
    /// A link of the console is chosen: its text, and what it is about.
    Link {
        text: &'e [u8],
        about: &'e [u8],
    },
    /// A console command that the program has made, for one of this client's players.
    Command {
        seat: usize,
        line: &'e [u8],
    },
    /// The words of the console command `cl_cmd`.
    GameCommand(&'e [u8]),
    PlayerChanged(usize),
    ServerChanged,
    /// The entity of the map with this place in it is another.
    MapEntity {
        place: i32,
        text: &'e [u8],
    },
    Damage {
        seat: usize,
        saved: f32,
        taken: f32,
        from: Vec3,
    },
    Print {
        text: &'e [u8],
        level: i32,
    },
    /// A command that the server gives the console, without its end of the line.
    Stuffed {
        seat: usize,
        line: &'e [u8],
    },
    Centre {
        seat: usize,
        text: &'e [u8],
    },
    Angles {
        seat: usize,
        angles: [f32; 3],
        turn: Turn,
    },
    Sound(ServerSound<'e>),
}

/// Whether a message says how long the program's part of it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    Given,
    Unknown,
}

/// A part of the server's message that is the program's to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packet {
    /// `svc_temp_entity`: the engine's own, when the program does not take it.
    TempEntity,
    /// `svcfte_cgamepacket`.
    Event { seat: usize, length: Length },
    /// `svcfte_csqcentities`.
    Entities(Length),
}

const fn float(value: f32) -> [Slot; 3] {
    [Slot::from_f32(value), Slot::ZERO, Slot::ZERO]
}

fn number(value: i32) -> [Slot; 3] {
    float(int_to_float(value))
}

/// The number of an entity as a parameter.
fn as_number(entity: EdictNumber) -> [Slot; 3] {
    number(i32::try_from(entity.index()).unwrap_or(i32::MAX))
}

const fn one(slot: Slot) -> [Slot; 3] {
    [slot, Slot::ZERO, Slot::ZERO]
}

fn as_float(number: u32) -> f32 {
    double_to_float(number.into())
}

impl ServerCall<'_, '_, '_> {
    /// Tells the program of `event`: whether it has seen to it, so that the client does not
    /// (CSM-11.1).
    pub(super) fn tell_of(&mut self, event: Event<'_>) -> Result<bool, RunError> {
        match event {
            Event::Input(input) => self.tell_of_input(input),
            Event::Link { text, about } => {
                let parms = [text, about].map(|text| self.temporary(text));
                self.ask_program("CSQC_ConsoleLink", parms)
            }
            Event::Command { seat, line } => self.ask_with("CSQC_ConsoleCommand", seat, line),
            Event::GameCommand(words) => {
                let words = self.temporary(words);
                self.call_program("GameCommand", [words])
            }
            Event::PlayerChanged(place) => {
                let place = i32::try_from(place).unwrap_or(i32::MAX);
                let parms = [Slot::from_f32(int_to_float(place))];
                self.call_program("CSQC_PlayerInfoChanged", parms)
            }
            Event::ServerChanged => self.call_program("CSQC_ServerInfoChanged", []),
            Event::MapEntity { place, text } => {
                let parms = [Slot::from_i32(place), self.temporary(text)];
                self.call_program("CSQC_MapEntityEdited", parms)
            }
            Event::Damage {
                seat,
                saved,
                taken,
                from,
            } => {
                let from = from.get().map(Slot::from_f32);
                self.ask_at(
                    "CSQC_Parse_Damage",
                    seat,
                    &[float(saved), float(taken), from],
                )
            }
            Event::Print { text, level } => self.tell_of_print(text, level),
            Event::Stuffed { seat, line } => {
                let mut line = line.to_vec();
                line.push(b'\n');
                self.ask_with("CSQC_Parse_StuffCmd", seat, &line)?;
                Ok(self.client_function("CSQC_Parse_StuffCmd") != 0)
            }
            Event::Centre { seat, text } => {
                let done = self.ask_with("CSQC_Parse_CenterPrint", seat, text)?;
                let darkplaces = match self.side().flavour {
                    Flavour::Fte => false,
                    Flavour::DarkPlaces => self.client_function("CSQC_Parse_CenterPrint") != 0,
                };
                Ok(done || darkplaces)
            }
            Event::Angles { seat, angles, turn } => {
                let turn = match turn {
                    Turn::To => 0.0,
                    Turn::By => 1.0,
                };
                let parms = [angles.map(Slot::from_f32), float(turn)];
                self.ask_at("CSQC_Parse_SetAngles", seat, &parms)
            }
            Event::Sound(sound) => self.tell_of_sound(&sound),
        }
    }

    /// Asks the program's function `name`, at the view of player `seat`, about a text.
    fn ask_with(&mut self, name: &str, seat: usize, text: &[u8]) -> Result<bool, RunError> {
        let text = self.temporary(text);
        self.ask_at(name, seat, &[one(text)])
    }

    /// Asks the program's function `name`, at the view of player `seat`.
    fn ask_at(&mut self, name: &str, seat: usize, parms: &[[Slot; 3]]) -> Result<bool, RunError> {
        let function = self.client_function(name);
        if function == 0 {
            return Ok(false);
        }
        self.choose_seat(Some(seat));
        self.ask_function(function, parms)
    }

    fn ask_function(&mut self, function: i32, parms: &[[Slot; 3]]) -> Result<bool, RunError> {
        self.set_parm_slots(parms);
        self.run(function)?;
        Ok(self.returned().as_f32() != 0.0)
    }

    /// `CSQC_InputEvent`, unless the program is one that `dpcompat_csqcinputeventtypes` keeps this
    /// kind of event from (CSM-11.2).
    fn tell_of_input(&mut self, input: Input) -> Result<bool, RunError> {
        let function = self.client_function("CSQC_InputEvent");
        let kinds = self.setting_named("dpcompat_csqcinputeventtypes", ALL_KINDS);
        let kind = input.kind();
        if function == 0 || kind >= float_to_int(kinds) {
            return Ok(false);
        }
        let screen = self.side().frame.screen;
        let on_screen = |[across, down]: [f32; 2]| {
            let [width, height] = screen.size;
            let [dots_across, dots_down] = screen.pixels;
            [across * width / dots_across, down * height / dots_down]
        };
        let [a, b, c] = match input {
            Input::Key {
                going,
                key,
                character,
                device: on,
            } => {
                let held = &mut self.side().held;
                let was_down = match going {
                    Going::Down => {
                        held.insert((key, on));
                        true
                    }
                    Going::Up => held.remove(&(key, on)) || key == KeyNumber::default(),
                };
                // The key went down while something else had the keys.
                if !was_down {
                    return Ok(false);
                }
                [
                    int_to_float(key.for_program()),
                    int_to_float(character),
                    as_float(on),
                ]
            }
            Input::MouseMoved { by: at, device: on }
            | Input::MouseAt {
                place: at,
                device: on,
            } => {
                let [across, down] = on_screen(at);
                [across, down, as_float(on)]
            }
            Input::Stick {
                axis,
                value,
                device: on,
            } => [int_to_float(axis), value, as_float(on)],
            Input::Accelerated(by) | Input::Turned(by) => by,
        };
        self.side().told_key = [a, b];
        let done = self.ask_function(function, &[number(kind), float(a), float(b), float(c)]);
        self.side().told_key = [0.0; 2];
        done
    }

    /// `CSQC_ParsePrint`: the program gets whole lines (CSM-11.4).
    fn tell_of_print(&mut self, text: &[u8], level: i32) -> Result<bool, RunError> {
        const CHAT: u8 = 1;
        let function = self.client_function("CSQC_Parse_Print");
        if function == 0 {
            return Ok(false);
        }
        let buffer = &self.side().printed;
        let mut rest = match text {
            [CHAT, rest @ ..] if buffer.first() == Some(&CHAT) => rest,
            _ => text,
        };
        while !rest.is_empty() {
            let buffer = &mut self.side().printed;
            let line = rest.iter().position(|byte| *byte == b'\n');
            let end = line.map_or(rest.len(), |line| line.saturating_add(1));
            let room = PRINT_BUFFER.saturating_sub(buffer.len());
            let (part, later) = rest.split_at_checked(end.min(room)).unwrap_or((rest, &[]));
            buffer.extend_from_slice(part);
            rest = later;
            if line.is_some() || end > room {
                let whole = core::mem::take(buffer);
                let whole = self.temporary(&whole);
                self.ask_function(function, &[one(whole), number(level)])?;
            }
        }
        Ok(true)
    }

    /// `CSQC_StartSound`: whether the program played the sound itself (CSM-11.5).
    fn tell_of_sound(&mut self, sound: &ServerSound<'_>) -> Result<bool, RunError> {
        let entity = self.side().entities.get(&sound.entity).copied();
        let place = sound.place.get().map(Slot::from_f32);
        let volume = float(sound.volume);
        let attenuation = float(sound.attenuation);
        let flags = float(as_float(sound.flags));
        let event = self.client_function("CSQC_Event_Sound");
        if event != 0 {
            let name = one(self.temporary(sound.name));
            self.set_self(entity.unwrap_or_default());
            let parms = [
                as_number(sound.entity),
                number(sound.channel),
                name,
                volume,
                attenuation,
                place,
                float(sound.pitch * PERCENT),
                flags,
            ];
            return self.ask_function(event, &parms);
        }
        let function = self.client_function("CSQC_ServerSound");
        let Some(entity) = entity.filter(|_| function != 0) else {
            return Ok(false);
        };
        let name = one(self.temporary(sound.name));
        self.set_self(entity);
        let parms = [
            number(sound.channel),
            name,
            place,
            volume,
            attenuation,
            flags,
            float(sound.starts_at),
        ];
        self.ask_function(function, &parms)
    }

    pub(super) fn set_self(&mut self, entity: EdictNumber) {
        let value = Slot::from_i32(self.value_of(entity.index()));
        self.set_named_global("self", [value]);
    }

    /// `CSQC_Input_Frame`: lets the program change what player `seat` asks for (CSM-8.2).
    pub(super) fn change_move(&mut self, seat: usize, asked: Move) -> Result<Move, RunError> {
        let function = self.client_function("CSQC_Input_Frame");
        if function == 0 {
            return Ok(asked);
        }
        self.choose_seat(Some(seat));
        self.show_clocks();
        let sequence = self.side().frame.sequence;
        self.show_number("clientcommandframe", sequence);
        self.show_move(&asked);
        self.run(function)?;
        Ok(self.asked_move(asked))
    }

    /// The server's time and how long the client has been on the map.
    fn show_clocks(&mut self) {
        let side = self.side();
        let server_time = side.frame.server_time;
        let since = side.frame.now - side.map_started_at;
        self.show_time("time", server_time);
        self.show_time("cltime", since);
    }

    /// Has the program read its part of a message; whether it did (CSM-11.6).
    pub(super) fn read_packet(
        &mut self,
        reader: &mut Reader<'_>,
        packet: Packet,
    ) -> Result<bool, ProgramError> {
        self.side().incoming = Incoming::of(reader);
        let done = match packet {
            Packet::TempEntity => self.read_temp_entity().map_err(ProgramError::from),
            Packet::Event { seat, length } => self.read_event(seat, length),
            Packet::Entities(length) => self.read_entities(length).map(|()| true),
        };
        let incoming = core::mem::take(&mut self.side().incoming);
        incoming.give_back(reader);
        done
    }

    fn read_temp_entity(&mut self) -> Result<bool, RunError> {
        let function = self.client_function("CSQC_Parse_TempEntity");
        if function == 0 {
            return Ok(false);
        }
        let start = self.side().incoming.at;
        let took_it = self.read_with(function)?;
        if !took_it {
            let incoming = &mut self.side().incoming;
            incoming.at = start;
            incoming.state = Reading::Good;
        }
        Ok(took_it)
    }

    /// Runs `function`, which may read the message.
    fn read_with(&mut self, function: i32) -> Result<bool, RunError> {
        self.side().incoming.allowed = Allowed::Yes;
        self.run(function)?;
        self.side().incoming.allowed = Allowed::No;
        Ok(self.returned().as_f32() != 0.0)
    }

    fn read_event(&mut self, seat: usize, length: Length) -> Result<bool, ProgramError> {
        let functions = ["CSQC_Parse_Event", "CSQC_Parse_TempEntity"];
        let function = functions
            .map(|name| self.client_function(name))
            .into_iter()
            .find(|function| *function != 0);
        let incoming = &mut self.side().incoming;
        let end = match length {
            Length::Given => {
                let size = incoming.read(|m| m.short().to_le_bytes());
                let [low, high, ..] = size;
                Some(
                    incoming
                        .at
                        .saturating_add(u16::from_le_bytes([low, high]).into()),
                )
            }
            Length::Unknown => None,
        };
        let Some(function) = function else {
            let Some(end) = end else {
                let first = incoming.read(|m| m.byte());
                return Err(ProgramError::NoEvents(first));
            };
            incoming.go_to(end);
            return Ok(false);
        };
        self.choose_seat(Some(seat));
        self.read_with(function)?;
        let at = self.side().incoming.at;
        if let Some(end) = end.filter(|end| *end != at) {
            let over = byte_count(at).wrapping_sub(byte_count(end));
            self.print_text(&format!(
                "Gamecode misread a gamecode packet ({over} bytes too much)\n"
            ));
            self.side().incoming.go_to(end);
        }
        Ok(true)
    }

    fn print_text(&mut self, text: &str) {
        let fte = &mut self.server.builtins.engine_mut().fte;
        fte.print(text.as_bytes());
    }

    /// `CSQC_ParseEntities`: the entities that the server's program sends with their own functions
    /// (CSM-11.7).
    fn read_entities(&mut self, length: Length) -> Result<(), ProgramError> {
        let update = self.client_function("CSQC_Ent_Update");
        if update == 0 {
            return Err(ProgramError::NoEntities);
        }
        self.show_clocks();
        let side = self.side();
        let (times, flavour) = (side.frame.message_times, side.flavour);
        let (sequence, answered) = (side.frame.sequence, side.frame.answered);
        if let Some([before, latest]) = times {
            self.show_time("servertime", latest);
            self.show_time("serverprevtime", before);
            self.show_time("serverdeltatime", latest - before);
        }
        match flavour {
            Flavour::Fte => {
                self.show_number("clientcommandframe", sequence);
                self.show_number("servercommandframe", answered);
            }
            Flavour::DarkPlaces => {}
        }
        loop {
            let incoming = &mut self.side().incoming;
            let first = incoming.read(|m| m.short().cast_unsigned() & u32::from(u16::MAX));
            let goes = first & GOES != 0;
            let named = if first & HAS_MORE == 0 {
                first & !GOES
            } else {
                let more = incoming.read(|m| m.byte()).cast_unsigned();
                (first & LOW_BITS) | (more << MORE_SHIFT)
            };
            if (named == 0 && !goes) || incoming.state == Reading::PastTheEnd {
                return Ok(());
            }
            let named = EdictNumber::new(usize::try_from(named).unwrap_or(0));
            if !goes {
                self.read_sent_entity(named, update, length)?;
            } else if named == EdictNumber::default() {
                return Err(ProgramError::RemovesWorld);
            } else if let Some(entity) = self.side().entities.remove(&named) {
                self.entity_goes(entity)?;
            }
        }
    }

    /// `CSQC_EntRemove`: the program is to remove the entity, which the engine does for one that
    /// has no function for it.
    pub(super) fn entity_goes(&mut self, entity: EdictNumber) -> Result<(), RunError> {
        let function = self.client_function("CSQC_Ent_Remove");
        if function != 0 {
            self.set_self(entity);
            return self.run(function);
        }
        self.server.collision.unlink(entity.index());
        self.as_builtin(|call| {
            let now = call.server.builtins.engine().fte.entity_clock;
            call.call().free_entity(entity, now.unwrap_or(0.0));
        });
        Ok(())
    }

    fn read_sent_entity(
        &mut self,
        named: EdictNumber,
        update: i32,
        length: Length,
    ) -> Result<(), ProgramError> {
        let incoming = &mut self.side().incoming;
        let size = match length {
            Length::Given => Some(incoming.read(|m| m.short())),
            Length::Unknown => None,
        };
        let start = incoming.at;
        let spawn = self.client_function("CSQC_Ent_Spawn");
        let known = self.side().entities.get(&named).copied();
        let entity = match known {
            Some(entity) => entity,
            None if spawn != 0 => {
                self.set_self(EdictNumber::default());
                self.set_parm_slots(&[as_number(named)]);
                self.run(spawn)?;
                self.program_self()
            }
            None => {
                let entity =
                    self.as_builtin(|call| call.read(|call| call.call().spawn_entity()))?;
                let [number, ..] = as_number(named);
                self.set_extra_slots(entity.index(), "entnum", [number]);
                entity
            }
        };
        self.side().entities.insert(named, entity);
        self.set_self(entity);
        let is_new = if known.is_none() { 1.0 } else { 0.0 };
        self.set_parm_slots(&[float(is_new)]);
        self.read_with(update)?;
        if spawn != 0 {
            let entity = self.program_self();
            self.side().entities.insert(named, entity);
        }
        let Some(size) = size else {
            return Ok(());
        };
        let incoming = &self.side().incoming;
        let (at, next) = (incoming.at, incoming.next());
        let read = byte_count(at).wrapping_sub(byte_count(start));
        if read != size {
            let how = if read > size { "overread" } else { "underread" };
            self.print_text(&format!(
                "CSQC {how} entity {}. Size {size}, read {read}, \
                 first byte is {next}({next:x})\n",
                named.index()
            ));
        }
        let size = usize::try_from(size).unwrap_or(0);
        self.side().incoming.go_to(start.saturating_add(size));
        Ok(())
    }

    fn program_self(&self) -> EdictNumber {
        EdictNumber::new(self.edict_of(self.named_global("self").unwrap_or(Slot::ZERO).as_i32()))
    }
}

/// A count of a message's bytes, which is never as large as an `int`.
fn byte_count(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}
