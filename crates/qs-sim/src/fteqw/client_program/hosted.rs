// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_Init
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, MP_Init

//! What the client's own program and its menu's have in common: a machine and a world of its own,
//! and what the client lends it for as long as a call takes.

use qc_builtins::EngineState;
use qc_builtins::engine_state::{EngineProfile, EngineStrings, Precache};
use qc_builtins::fte::ProgramKind;
use qc_builtins::fte::extensions::Logic;
use qc_builtins::fte::system::Host;
use qc_edict::EdictCapacity;
use qc_progs::{Game, OpcodeSet, Progs};
use qc_vm::{Machine, MachineError, ServerState};
use qs_bsp::Bsp;

use super::side::{Access, Asked, ClientSide, Flavour};
use super::{ClientDevices, Lent};
use crate::clients::Clients;
use crate::messages::{ProgsCrc, ServerMessages};
use crate::rerelease::BuiltinTable;
use crate::server::{ModelFiles, Server, ServerCall};

/// What a program of the client's is put into its machine with.
pub(super) struct HostedStart<'s, 'b> {
    pub(super) kind: ProgramKind,
    pub(super) capacity: EdictCapacity,
    /// The map, such as `e1m1`, empty for none.
    pub(super) map: &'s str,
    pub(super) bsp: &'s Bsp<'b>,
    pub(super) devices: ClientDevices,
    pub(super) models: ModelFiles,
    pub(super) system: Host,
    pub(super) access: Access,
}

/// A program that the client runs.
pub(super) struct Hosted {
    pub(super) machine: Machine,
    pub(super) server: Server,
}

impl Hosted {
    pub(super) fn new(
        progs: &Progs<'_>,
        start: HostedStart<'_, '_>,
        lent: &mut Lent<'_>,
    ) -> Result<Self, MachineError> {
        let mut machine = Machine::for_client_program(progs, start.capacity)?;
        let game = machine.edicts().layout().game();
        let submodels = start.bsp.models.len().saturating_sub(1);
        let mut engine = EngineState::new(start.map, submodels, 0);
        engine.strings = EngineStrings::for_opcodes(OpcodeSet::Fteqw);
        engine.clock = 0.0;
        engine.server_active = false;
        engine.profile = EngineProfile::Fteqw;
        core::mem::swap(&mut engine.cvars, lent.settings);
        engine.start_fteqw(start.kind, game, Logic::Original);
        core::mem::swap(&mut engine.cvars, lent.settings);
        engine.fte.host = start.system;
        engine.fte.entity_clock = Some(lent.frame.now);
        machine.name_builtins(progs, |name| {
            u32::try_from(engine.fte.numbers.map_named(name)?).ok()
        });
        let crc = ProgsCrc {
            header: progs.header().crc,
            file: 0,
        };
        let messages = ServerMessages::new(start.bsp, crc, game);
        let palette = engine.fte.host.system().read(b"gfx/palette.lmp");
        let mut server = Server::new(
            engine,
            start.map,
            start.bsp,
            start.models,
            BuiltinTable::default(),
            Clients::none(),
            messages,
        );
        let mut side = ClientSide::new(
            start.access,
            Flavour::of(progs.header().crc),
            lent.frame.now,
        );
        side.palette = palette.unwrap_or_default();
        side.map_text = start.bsp.entities().to_vec();
        side.devices = start.devices;
        side.world.name = format!("maps/{}.bsp", start.map);
        server.fteqw.client = Some(Box::new(side));
        // The program may change the world until it has started.
        server.run_state = ServerState::Loading;
        Ok(Self { machine, server })
    }

    pub(super) fn game(&self) -> Game {
        self.machine.edicts().layout().game()
    }

    /// The server gives its model or sound of number `number` a name.
    pub(super) fn learn(&mut self, kind: Precache, number: usize, name: &str) {
        let game = self.game();
        self.server.learn(kind, number, name, game);
    }

    /// Runs `body` with what the client lends.
    pub(super) fn lend<T, E>(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        body: impl FnOnce(&mut ServerCall<'_, '_, '_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.swap(lent);
        let now = self.server.fteqw.client.as_ref().map(|side| side.frame.now);
        self.server.builtins.engine_mut().fte.entity_clock = now;
        let mut call = ServerCall::in_frame(&mut self.machine, progs, &mut self.server);
        let done = body(&mut call);
        self.server.print_ftes();
        self.swap(lent);
        done
    }

    fn swap(&mut self, lent: &mut Lent<'_>) {
        core::mem::swap(&mut self.server.builtins.engine_mut().cvars, lent.settings);
        if let Some(side) = &mut self.server.fteqw.client {
            core::mem::swap(&mut side.frame, lent.frame);
        }
    }

    /// The program's end, once it has been told of it.
    pub(super) fn end(&mut self) {
        self.server.end_fteqw(&self.machine);
    }

    /// What the program asks of the client. The bytes and the texts are given once.
    pub(super) fn take_asked(&mut self) -> Asked {
        let Some(side) = &mut self.server.fteqw.client else {
            return Asked::default();
        };
        let kept = Asked {
            pause: side.asked.pause,
            sensitivity: side.asked.sensitivity,
            mouse: side.asked.mouse,
            cursor: side.asked.cursor.clone(),
            caption: side.asked.caption.clone(),
            ..Asked::default()
        };
        core::mem::replace(&mut side.asked, kept)
    }

    /// What the program has printed since this was last asked.
    pub(super) fn take_console(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.server.console_out)
    }

    /// The commands that the program has given the console since this was last asked.
    pub(super) fn take_commands(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.server.builtins.engine_mut().command_buffer)
    }

    /// The names of the console commands that the program has made.
    pub(super) fn commands(&self) -> &[Vec<u8>] {
        &self.server.fteqw.commands
    }
}
