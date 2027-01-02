// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SendClientPrespawnInfo

//! What each client is still to be told of the level's names and light styles. A program may set
//! hundreds in one frame, which no message has room for, so each frame tells a part
//! (FTEBI-30.11).

use qc_builtins::engine_state::{LIMIT_MAX_LIGHTSTYLES, Precache};
use qc_builtins::info::InfoTable;
use qc_progs::Game;
use qc_vm::RunError;

use super::Delivery;
use crate::clients::{ClientId, ClientSlot, SlotKind};
use crate::messages::NET_MAX_MSGLEN;
use crate::messages::quakeworld::LIST_STOP;
use crate::protocol::fteqw::{PRECACHE_EFFECT, PRECACHE_SOUND, SVC_PRECACHE};
use crate::server::ServerCall;

/// Something that a client is told of. Its message is made as it is sent, so one that changes
/// while it waits is told of once, as it is then.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Subject {
    /// A model, by its number in the list.
    Model(usize),
    Sound(usize),
    /// A particle effect, of which the first is number 1.
    Effect(usize),
    /// An effect that the program has made, by its number.
    CustomEffect(usize),
    LightStyle(usize),
    /// A key of the server's info string or of a client's.
    Info(InfoTable, Vec<u8>),
}

impl ServerCall<'_, '_, '_> {
    /// Has every client that is here, or is coming in, told of `subject`.
    pub(super) fn tell_all_of(&mut self, subject: &Subject) {
        for slot in self.server.clients.iter_mut() {
            if slot.is_told() {
                slot.fte.waiting.insert(subject.clone());
            }
        }
    }

    /// Has client `id`, which comes in, told of the effects, and of the light styles that id's
    /// messages to it do not have (FTEBI-28.2, FTEBI-30.7, FTEBI-32.2).
    pub(in crate::messages) fn tell_entering(&mut self, id: ClientId) {
        let fte = &self.server.fte;
        let effects = (1..=fte.effects.len()).map(Subject::Effect);
        let custom = (0..fte.custom_effects.len()).map(Subject::CustomEffect);
        let effects = effects.chain(custom);
        let styles = self.server.builtins.engine().lightstyles.iter().enumerate();
        let styles = styles
            .skip(LIMIT_MAX_LIGHTSTYLES)
            .filter(|(_, text)| text.is_some())
            .map(|(style, _)| Subject::LightStyle(style));
        if let Some(slot) = self.server.clients.get_mut(id)
            && slot.kind == SlotKind::Local
        {
            slot.fte.waiting.extend(effects.chain(styles));
        }
    }

    /// Sends each client that plays what it waits for, until its message is half full.
    pub(in crate::messages) fn tell_waiting(&mut self) -> Result<(), RunError> {
        self.note_changed_keys();
        for id in self.server.clients.max().ids() {
            while self.is_playing(id) && self.has_room(id) {
                let slot = self.server.clients.get_mut(id);
                let Some(subject) = slot.and_then(|slot| slot.fte.waiting.pop_first()) else {
                    break;
                };
                if let Some(message) = self.message_about(&subject) {
                    self.send(id, Delivery::Reliable, &message)?;
                }
            }
        }
        Ok(())
    }

    /// Tells client `id` of `subject` now when it waits for that, so that what is sent next may
    /// name it.
    pub(super) fn tell_now(&mut self, id: ClientId, subject: &Subject) -> Result<(), RunError> {
        let slot = self.server.clients.get_mut(id);
        if !slot.is_some_and(|slot| slot.fte.waiting.remove(subject)) {
            return Ok(());
        }
        match self.message_about(subject) {
            Some(message) => self.send(id, Delivery::Reliable, &message),
            None => Ok(()),
        }
    }

    /// Whether client `id`'s message is less than half full, and none waits for room before it.
    pub(super) fn has_room(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        let (held, most) = match self.game() {
            Game::QuakeWorld => {
                let link = self.client_link(id);
                (link.map_or(0, |link| link.netchan.message.len()), LIST_STOP)
            }
            Game::Quake | Game::Hexen2 => (
                slot.map_or(0, |slot| slot.message.len()),
                NET_MAX_MSGLEN.div_euclid(2),
            ),
        };
        held < most && !slot.is_some_and(ClientSlot::is_backed_up)
    }

    fn message_about(&self, subject: &Subject) -> Option<Vec<u8>> {
        let engine = self.server.builtins.engine();
        let listed = |kind, number: usize| {
            let name = engine.precache_names(kind).get(number)?;
            Some(name.as_bytes())
        };
        let (number, name) = match *subject {
            Subject::Model(number) => (number, listed(Precache::Model, number)?),
            Subject::Sound(number) => (number | PRECACHE_SOUND, listed(Precache::Sound, number)?),
            Subject::Effect(number) => {
                let name = self.server.fte.effects.get(number.checked_sub(1)?)?;
                (number | PRECACHE_EFFECT, name.as_slice())
            }
            Subject::CustomEffect(number) => return self.looks_message(number),
            Subject::LightStyle(style) => return Some(self.style_message(style)),
            Subject::Info(table, ref key) => return self.key_message(table, key),
        };
        // `svcfte_precache` (FTEBI-30.3).
        Some(self.message_of(|message| {
            message.write_byte(SVC_PRECACHE);
            message.write_short(i32::try_from(number).unwrap_or(0));
            message.write_string(name);
        }))
    }
}
