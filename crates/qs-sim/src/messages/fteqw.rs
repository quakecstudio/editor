// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_StuffcmdToClient, SV_StuffcmdToClient_Unreliable

//! What FTEQW's server tells its clients that id's does not, and its builtins that do it: names
//! added to the lists late ([`names`]), coloured light styles ([`lights`]), texts and prompts
//! ([`texts`]), the boxes of models ([`models`]), messages that the program writes itself
//! ([`writing`], [`sending`]), sounds ([`sounds`]), effects ([`effects`], [`custom_effects`]),
//! pictures on the screen ([`pictures`]), which entities a client sees ([`snapshot`]) and what it is
//! told of them ([`states`], [`deltas`]), the entities of its own program ([`program_entities`]),
//! and the numbers about its player ([`stats`]).

mod custom_effects;
mod deltas;
mod effects;
mod format;
mod infos;
mod lights;
mod models;
mod names;
mod pictures;
mod program_entities;
mod saved;
mod sending;
mod snapshot;
mod sounds;
mod states;
mod stats;
mod texts;
mod waiting;
mod writing;

pub use deltas::{ToldEntities, Viewer};
pub(crate) use saved::{split_block, split_saved};
pub(crate) use texts::MoveUse;

use std::collections::{BTreeMap, BTreeSet};

use qc_builtins::fte::{FteError, Function};
use qc_progs::Game;
use qc_vm::{ErrorKind, FieldRoom, RunError};
use qs_units::Vec3;

use self::custom_effects::CustomEffect;
use self::models::ModelsGiven;
use self::snapshot::{Gib, Viewing};
use self::stats::ProgramStats;
use self::texts::{LastMove, Prompt};
use self::waiting::Subject;
use super::quakeworld::Delivery;
use super::{Message, Overflow};
use crate::clients::{ClientId, ClientSlot, NameChanges, SlotKind};
use crate::protocol::Protocol;
use crate::run_cmd::fteqw::Commands;
use crate::server::{Life, ServerCall, Waiting};

/// `sv.nqmulticast.maxsize`: the longest message.
pub(super) const LONGEST_MESSAGE: usize = 65536;

/// What FTEQW's server keeps of a level for its clients, beside what id's does.
#[derive(Clone, Debug, Default)]
pub(crate) struct FteLevel {
    /// The colour of each light style that the program has set (FTEBI-32.1).
    style_colors: BTreeMap<usize, Vec3>,
    /// `vw_model_precache` (FTEBI-30.6).
    weapon_models: Vec<Vec<u8>>,
    /// `particle_precache`, whose first is number 1 (FTEBI-30.7).
    effects: Vec<Vec<u8>>,
    /// `sv.customtents` (FTEBI-28.1).
    custom_effects: Vec<CustomEffect>,
    models: ModelsGiven,
    /// How long the game has stood still, in seconds (FTEBI-35.6).
    pub(crate) paused_for: f64,
    /// `sv.skipbprintclient`: the client whose `ClientConnect` runs (FTEBI-25.2).
    connecting: Option<ClientId>,
    /// Whether a program that is added may give the entities more fields. It may while the
    /// level's programs start (FTEVM-24.4).
    pub(crate) field_room: FieldRoom,
    /// Whether the program has been told that the level ends (FTEBI-38.9).
    pub(crate) life: Life,
    /// The client that reads what the console prints (FTEBI-39.2).
    pub(crate) reader: Option<ClientId>,
    /// The commands that wait until no function of the program runs.
    pub(crate) waiting: Vec<Waiting>,
    /// The console commands that the program has made (FTEBI-39.5).
    pub(crate) commands: Vec<Vec<u8>>,
    /// `pr_teamfield`: the field that has the name of each player's team (FTEBI-39.6).
    pub(crate) team_field: Option<usize>,
    /// What each client has been told.
    views: BTreeMap<ClientId, Viewing>,
    /// The entities that flash in this frame's messages (FTENET-2.4).
    flashes: BTreeSet<usize>,
    /// The message about each entity that never moves (FTENET-3.8).
    statics: Vec<Vec<u8>>,
    /// The models that a client without gibs is not told of, once they are read (FTENET-2.8).
    gibs: Option<Vec<Gib>>,
    /// Where the camera of the map's sky room stands.
    sky_room: Option<Vec3>,
    /// The highest entity whose `SendFlags` were taken in this frame (FTENET-4.2).
    flagged: usize,
    /// What `SendEntity` writes, while it runs.
    program_message: Option<Vec<u8>>,
    /// The numbers that the program has its clients told of (FTENET-5.4).
    stats: ProgramStats,
}

/// What FTEQW's server keeps of a client, beside what the game's own does.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FteClient {
    /// `centerprintstring`: the text for the middle of its screen that it is still to be sent
    /// (FTEBI-25.5).
    centerprint: Option<Vec<u8>>,
    /// What it is asked (FTEBI-25.11).
    prompt: Option<Prompt>,
    last_move: LastMove,
    /// `userid` (FTEBI-34.1). QuakeWorld's clients have their own.
    pub(crate) userid: i32,
    /// The names that it has taken of late (FTEBI-34.6).
    pub(crate) names: NameChanges,
    /// `viewent`: the entity whose eyes it looks through, when that is not its own (FTENET-6.2).
    camera: Option<usize>,
    /// The last two bytes that the program wrote to it one by one, without anything after them.
    written: [Option<u8>; 2],
    /// What it is still to be told of (FTEBI-30.11).
    waiting: BTreeSet<Subject>,
    /// `msecs`: how long a bot of the program's has not moved yet, in milliseconds (FTEBI-33.12).
    pub(crate) unmoved: f64,
    /// What the server keeps of its commands.
    pub(crate) commands: Commands,
}

impl FteClient {
    /// What goes on to the next level, where the client looks through its own eyes again.
    pub(crate) fn on_next_level(self) -> Self {
        Self {
            camera: None,
            ..self
        }
    }

    /// The entity whose eyes it was last told to look through.
    #[cfg(test)]
    pub(crate) const fn camera(&self) -> Option<usize> {
        self.camera
    }
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one that tells the clients something, or that changes what
    /// they will be told.
    pub(crate) fn fte_message(&mut self, function: Function) -> Option<Result<(), RunError>> {
        self.name_builtin(function)
            .or_else(|| self.light_builtin(function))
            .or_else(|| self.text_builtin(function))
            .or_else(|| self.model_builtin(function))
            .or_else(|| self.write_builtin(function))
            .or_else(|| self.sound_builtin(function))
            .or_else(|| self.effect_builtin(function))
            .or_else(|| self.custom_effect_builtin(function))
            .or_else(|| self.picture_builtin(function))
            .or_else(|| self.telling_builtin(function))
    }

    /// What goes before the messages of a frame: what each client waits for, and what the program
    /// has done to its entities since the last ones.
    pub(super) fn start_fte_messages(&mut self) -> Result<(), RunError> {
        self.follow_players()?;
        self.tell_centres()?;
        self.tell_waiting()?;
        self.tell_statics()?;
        if self.is_ftes() {
            self.start_snapshots();
        }
        Ok(())
    }

    /// Answers `function` when it is one that says what the clients are told of the entities and of
    /// their players.
    fn telling_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Makestatic => self.makestatic(),
            Function::Clientstat => self.clientstat(),
            Function::Globalstat => self.globalstat(),
            Function::Pointerstat => self.pointerstat(),
            Function::Setsendneeded => self.set_send_needed(),
            _ => return None,
        })
    }

    /// Runs `function`, which the program has for client `id` as it comes in. While that is
    /// `ClientConnect`, FTE sends the client no `bprint` (FTEBI-25.2).
    pub(crate) fn run_entry(&mut self, id: ClientId, function: i32) -> Result<(), RunError> {
        let connects = function == self.global("ClientConnect").as_i32();
        self.server.fte.connecting = connects.then_some(id);
        let ran = self.run(function);
        self.server.fte.connecting = None;
        ran
    }

    /// `PR_GetStringOfs`: the text of parameter `n`.
    pub(crate) fn parm_text(&mut self, n: u16) -> Vec<u8> {
        let value = self.vm.parm_raw(n);
        let (machine, progs) = self.vm.program();
        let engine = self.server.builtins.engine_mut();
        engine.text_of(machine, progs, value)
    }

    /// `PF_VarString`: the texts of the parameters from `first` on, joined.
    pub(crate) fn parm_texts(&mut self, first: u16) -> Result<Vec<u8>, RunError> {
        let (machine, progs) = self.vm.program();
        let engine = self.server.builtins.engine_mut();
        let joined = engine.joined_text(machine, progs, first);
        joined.map_err(|error| {
            self.vm.run_error(ErrorKind::Builtin {
                message: error.to_string(),
            })
        })
    }

    /// `RETURN_TSTRING`, or the null string for no text.
    pub(crate) fn return_text(&mut self, text: Option<Vec<u8>>) -> Result<(), RunError> {
        let strings = &mut self.server.builtins.engine_mut().strings;
        let value = text.map_or(0, |text| strings.set_temp(text));
        self.set_return_int(value)
    }

    /// `PR_BIError` (FTEBI-2.4): the program ends, or for a developer the call gives 0.
    pub(crate) fn refuse(&mut self, error: FteError) -> Result<(), RunError> {
        let refused = self.server.builtins.engine_mut().refuse(error);
        refused.map_err(|error| {
            self.vm.run_error(ErrorKind::Builtin {
                message: error.to_string(),
            })
        })?;
        self.set_return_vector(Vec3::ZERO)
    }

    /// The client whose entity is number `n`.
    pub(crate) fn client_of(&self, n: usize) -> Option<ClientId> {
        ClientId::of_edict(n).filter(|id| self.server.clients.get(*id).is_some())
    }

    /// Whether a real client is in slot `id` and plays. A bot is sent nothing.
    fn is_playing(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(|slot| {
            slot.is_active() && slot.is_spawned() && slot.kind == SlotKind::Local
        })
    }

    /// The message that `write` writes, in the server's protocol.
    pub(crate) fn message_of(&self, write: impl FnOnce(&mut Message)) -> Vec<u8> {
        let mut message =
            Message::new(LONGEST_MESSAGE, Overflow::Fatal).with_protocol(self.message_protocol());
        write(&mut message);
        message.take()
    }

    /// The protocol that says how a message has coordinates and angles. QuakeWorld's has them as
    /// id's first one does.
    fn message_protocol(&self) -> Protocol {
        match self.game() {
            Game::QuakeWorld => Protocol::NETQUAKE.written_by_fte(),
            Game::Quake | Game::Hexen2 => self.server.messages.protocol,
        }
    }

    /// Sends client `id` the message `message`.
    pub(crate) fn send(
        &mut self,
        id: ClientId,
        delivery: Delivery,
        message: &[u8],
    ) -> Result<(), RunError> {
        match (self.game(), delivery) {
            (Game::QuakeWorld, Delivery::Reliable) => {
                self.reliable_block(id, message.len(), message)
            }
            (Game::QuakeWorld, Delivery::Datagram) => self.quake_world_datagram(id, message),
            (Game::Quake | Game::Hexen2, delivery) => {
                if let Some(slot) = self.server.clients.get_mut(id) {
                    let buffer = match delivery {
                        Delivery::Reliable => &mut slot.message,
                        Delivery::Datagram => &mut slot.datagram,
                    };
                    buffer.write_bytes(message);
                }
                Ok(())
            }
        }
    }

    /// Whether client `id` has reliable messages that wait for room, `num_backbuf>0`.
    fn is_backed_up(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(ClientSlot::is_backed_up)
    }
}

#[cfg(test)]
mod tests {
    use super::FteClient;

    // spec FTENET-6.2: on the next level a client looks through its own eyes, and the rest of what
    // the server keeps of it stays
    #[test]
    fn a_client_goes_on_to_the_next_level() {
        let stays = FteClient {
            userid: 3,
            unmoved: 5.0,
            ..FteClient::default()
        };
        let watches = FteClient {
            camera: Some(9),
            ..stays.clone()
        };
        assert_eq!(watches.on_next_level(), stays);
    }
}
