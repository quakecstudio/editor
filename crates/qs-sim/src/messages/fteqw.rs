// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_StuffcmdToClient, SV_StuffcmdToClient_Unreliable

//! What FTEQW's server tells its clients that id's does not, and its builtins that do it: names
//! added to the lists late ([`names`]), coloured light styles ([`lights`]), texts and prompts
//! ([`texts`]), and the boxes of models ([`models`]).

mod format;
mod lights;
mod models;
mod names;
mod texts;

pub(crate) use texts::MoveUse;

use std::collections::BTreeMap;

use qc_builtins::fte::{FteError, Function};
use qc_progs::Game;
use qc_vm::{ErrorKind, RunError};
use qs_units::Vec3;

use self::models::ModelsGiven;
use self::texts::{LastMove, Prompt};
use super::quakeworld::Delivery;
use super::{Message, Overflow};
use crate::clients::{ClientId, ClientSlot, SlotKind};
use crate::server::ServerCall;

/// `sv.nqmulticast.maxsize`: the longest message.
const LONGEST_MESSAGE: usize = 65536;

/// What FTEQW's server keeps of a level for its clients, beside what id's does.
#[derive(Clone, Debug, Default)]
pub(crate) struct FteLevel {
    /// The colour of each light style that the program has set (FTEBI-32.1).
    style_colors: BTreeMap<usize, Vec3>,
    /// `vw_model_precache` (FTEBI-30.6).
    weapon_models: Vec<Vec<u8>>,
    /// `particle_precache`, whose first is number 1 (FTEBI-30.7).
    effects: Vec<Vec<u8>>,
    models: ModelsGiven,
    /// `sv.skipbprintclient`: the client whose `ClientConnect` runs (FTEBI-25.2).
    connecting: Option<ClientId>,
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
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one that tells the clients something, or that changes what
    /// they will be told.
    pub(crate) fn fte_message(&mut self, function: Function) -> Option<Result<(), RunError>> {
        self.name_builtin(function)
            .or_else(|| self.light_builtin(function))
            .or_else(|| self.text_builtin(function))
            .or_else(|| self.model_builtin(function))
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
    fn parm_text(&mut self, n: u16) -> Vec<u8> {
        let value = self.vm.parm_raw(n);
        let (machine, progs) = self.vm.program();
        let engine = self.server.builtins.engine_mut();
        engine.text_of(machine, progs, value)
    }

    /// `PF_VarString`: the texts of the parameters from `first` on, joined.
    fn parm_texts(&mut self, first: u16) -> Result<Vec<u8>, RunError> {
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
    fn return_text(&mut self, text: Option<Vec<u8>>) -> Result<(), RunError> {
        let strings = &mut self.server.builtins.engine_mut().strings;
        let value = text.map_or(0, |text| strings.set_temp(text));
        self.set_return_int(value)
    }

    /// `PR_BIError` (FTEBI-2.4): the program ends, or for a developer the call gives 0.
    fn refuse(&mut self, error: FteError) -> Result<(), RunError> {
        let refused = self.server.builtins.engine_mut().refuse(error);
        refused.map_err(|error| {
            self.vm.run_error(ErrorKind::Builtin {
                message: error.to_string(),
            })
        })?;
        self.set_return_vector(Vec3::ZERO)
    }

    /// The client whose entity is number `n`.
    fn client_of(&self, n: usize) -> Option<ClientId> {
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
    fn message_of(&self, write: impl FnOnce(&mut Message)) -> Vec<u8> {
        let messages = &self.server.messages;
        let mut message = messages.message(LONGEST_MESSAGE, Overflow::Fatal);
        write(&mut message);
        message.take()
    }

    /// Sends client `id` the message `message`.
    fn send(&mut self, id: ClientId, delivery: Delivery, message: &[u8]) -> Result<(), RunError> {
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

    /// Sends every client that plays the message `message`.
    fn send_to_all(&mut self, delivery: Delivery, message: &[u8]) -> Result<(), RunError> {
        for id in self.server.clients.max().ids() {
            if self.is_playing(id) {
                self.send(id, delivery, message)?;
            }
        }
        Ok(())
    }

    /// Whether client `id` has reliable messages that wait for room, `num_backbuf>0`.
    fn is_backed_up(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(ClientSlot::is_backed_up)
    }
}
