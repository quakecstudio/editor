// SPDX-License-Identifier: GPL-3.0-or-later

//! What the server does when a program that runs under FTEQW calls a builtin (FTEBI).
//!
//! `qc-builtins` answers the builtins that need no map. The ones that do are answered here, and
//! the ones that are id's go to id's.

mod animations;
mod brushes;
mod client_commands;
pub mod client_program;
mod client_slot;
mod command;
mod commands;
pub mod consoles;
mod contents;
mod deltas;
mod effects;
mod entering;
mod game_folder;
mod hexen2;
mod hooks;
mod info;
mod input_line;
pub mod keys;
mod lights;
mod linking;
mod map;
mod model_hits;
mod models;
mod named;
mod physics;
mod pics;
mod placing;
mod player;
mod pmove;
mod precaching;
mod program_entities;
mod programs;
mod pusher;
mod routes;
mod scripts;
mod sending;
mod sent;
mod server_message;
mod serving;
mod setting_values;
mod skeletons;
mod slots;
mod snapshot;
mod solids;
mod sounds;
mod spawning;
mod start;
mod states;
mod stats;
mod surfaces;
mod telling;
mod tents;
mod trace;
mod tracks;
mod translating;
mod walking;
mod waypoints;
mod wire;
mod world;
mod writing;

use qc_builtins::engine_state::EngineState;
use qc_builtins::fte::{self, FteHost, Function, Triggers};
use qc_edict::EdictNumber;
use qc_vm::{Context, Machine, RunError};

use crate::clients::{ClientId, SlotKind};
use crate::protocol::EntAlpha;
use crate::server::{Server, ServerCall};

pub use game_folder::GameFolder;
pub use start::Start;

pub(crate) use commands::Waiting;
pub(crate) use hooks::{Handler, Sender};
pub(crate) use info::Tell;
pub(crate) use physics::FteServer;
pub(crate) use surfaces::{ModelIndex, Models};

/// What FTEQW's server adds to the messages of a game, for the client that reads them (FTENET).
pub mod network {
    pub use super::brushes::{AddedBrushes, Brush, BrushChange, BrushId};
    pub use super::deltas::{SentEntities, UpdateError};
    pub use super::linking::{
        EntityLight, EntityTrail, Flicker, Leaning, LightColor, LinkContext, LinkSettings, Linked,
        LinkedModel, LinkedModels, SteadyEffect, TrailLook,
    };
    pub use super::sent::{FrameChange, SentEntity, Shifted, SolidSize};
    pub use super::server_message::{
        EffectSettings, ExplosionSprite, LONGEST_MESSAGE, MessageContext, MessageError,
        MessageReader, PictureChange, ProgramRead, Recorded, ServerMessage, Spot, StatValue,
    };
    pub use super::stats::MAX_STATS;
    pub use super::surfaces::ModelIndex;
    pub use super::tracks::{Seen, Track, TrackSettings, Tracks};
}

use map::MapCall;
use skeletons::Skeletons;

impl FteHost for Server {
    fn engine_mut(&mut self) -> &mut EngineState {
        self.builtins.engine_mut()
    }

    fn link(
        &mut self,
        context: &mut Context<'_, '_>,
        entity: EdictNumber,
        triggers: Triggers,
    ) -> Result<(), RunError> {
        let mut call = ServerCall::in_builtin(context, self);
        match triggers {
            Triggers::Touched => call.link_and_touch(entity.index()),
            Triggers::Passed => call.link(entity.index()),
        }
    }

    fn unlink(&mut self, entity: EdictNumber) {
        self.collision.unlink(entity.index());
        self.messages.set_alpha(entity.index(), EntAlpha::DEFAULT);
        self.fteqw.fields.forget(entity.index());
        if let Some(client) = &mut self.fteqw.client {
            client.skins.take_off(entity);
        }
    }

    fn reads_messages(&self, entity: EdictNumber) -> bool {
        let client = ClientId::of_edict(entity.index());
        let slot = client.and_then(|id| self.clients.get(id));
        slot.is_none_or(|slot| match slot.kind {
            SlotKind::Local => true,
            SlotKind::Bot | SlotKind::HostBot => false,
        })
    }
}

impl ServerCall<'_, '_, '_> {
    /// `PR_RunThreads`: the functions of the program whose time it is go on (FTEBI-18.3).
    pub(crate) fn run_threads(&mut self) -> Result<(), RunError> {
        let waiting = self.server.builtins.engine_mut().fte.threads.take();
        for waiting in waiting {
            let engine = self.server.builtins.engine_mut();
            if let Some(thread) = engine.wake(waiting, self.vm.machine()) {
                self.vm.resume(self.server, &thread)?;
            }
        }
        Ok(())
    }
}

impl Server {
    /// A call of builtin `number` of FTEQW's table.
    pub(crate) fn fte_call(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), RunError> {
        let function = usize::try_from(number)
            .ok()
            .and_then(|number| self.builtins.engine().fte.numbers.function(number));
        let done = match function {
            Some(function) => self.answer(number, function, context),
            None => fte::fixme(number, self, context),
        };
        let kept = ServerCall::in_builtin(context, self).take_map_keys();
        let (machine, progs) = context.program();
        let engine = self.builtins.engine_mut();
        engine.follow_settings(machine, progs);
        self.print_ftes();
        done.and(kept)
    }

    /// The commands that wait until no function of the program runs.
    pub(crate) fn take_waiting(&mut self) -> Vec<Waiting> {
        self.fteqw.take_waiting()
    }

    /// Whom the console prints for.
    pub(crate) fn read_by(&mut self, reader: Option<ClientId>) {
        self.fteqw.reader = reader;
    }

    /// The program ends: what FTEQW's builtins kept for it goes (FTEBI-11.7).
    pub(crate) fn end_fteqw(&mut self, machine: &Machine) {
        self.fteqw.skeletons = Skeletons::default();
        self.builtins.engine_mut().end_fteqw(machine);
        self.print_ftes();
    }

    /// Puts what the builtins printed on the console.
    pub(crate) fn print_ftes(&mut self) {
        let printed = core::mem::take(&mut self.builtins.engine_mut().fte.console);
        self.con_printf(&printed);
    }

    fn answer(
        &mut self,
        number: u32,
        function: Function,
        context: &mut Context<'_, '_>,
    ) -> Result<(), RunError> {
        if let Some(done) = self.hexen2s_own(function, context) {
            return done;
        }
        if self.fteqw.client.is_some() {
            let mut call = MapCall {
                server: self,
                context,
            };
            if let Some(done) = call.client_answer(function, number) {
                return done;
            }
        }
        if let Some(done) = function.call(self, context) {
            return done;
        }
        let mut call = MapCall {
            server: self,
            context,
        };
        if let Some(done) = call.map(function) {
            return done;
        }
        if let Some(done) = call.place(function) {
            return done;
        }
        if let Some(done) = call.route(function) {
            return done;
        }
        if let Some(done) = call.tell(function) {
            return done;
        }
        if let Some(done) = call.sound(function) {
            return done;
        }
        if let Some(done) = call.effect(function) {
            return done;
        }
        if let Some(done) = call.write(function) {
            return done;
        }
        if let Some(done) = call.custom_effect(function) {
            return done;
        }
        if let Some(done) = call.picture(function) {
            return done;
        }
        if let Some(done) = call.model(function) {
            return done;
        }
        if let Some(done) = call.animation(function) {
            return done;
        }
        if let Some(done) = call.skeleton(function) {
            return done;
        }
        if let Some(done) = call.brush(function) {
            return done;
        }
        if let Some(done) = call.precache(function) {
            return done;
        }
        if let Some(done) = call.light(function) {
            return done;
        }
        if let Some(done) = call.slot(function) {
            return done;
        }
        if let Some(done) = call.info(function) {
            return done;
        }
        if let Some(done) = call.serve(function) {
            return done;
        }
        if let Some(done) = call.add_programs(function) {
            return done;
        }
        if let Some(done) = call.command(function) {
            return done;
        }
        if let Some(done) = call.hexen2_answer(function) {
            return done;
        }
        match function.id_number() {
            Some(id) => self.id_call(id, context),
            None => fte::fixme(number, self, context),
        }
    }
}
