// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, pr_builtin, PF_Fixme, PF_break, PF_coredump, PF_eprint

//! [`BaseBuiltins`]: the builtins a QuakeC program calls, all but the ones that need a map.
//!
//! Implements the dispatch of BUILTIN-1: the VM has checked the number is at least 1 and below
//! [`qc_vm::Builtins::limit`] when there is one (VM-14.7, QW-3.1) and set the argument count
//! (VM-14.1); this reads each builtin's arguments from the parameter slots and writes its
//! result to `OFS_RETURN` or the system globals (BUILTIN-1.3, BUILTIN-1.4, PROGS-18). A number
//! with no builtin fails with the `PF_Fixme` error (BUILTIN-1.2).
//!
//! The class pure builtins (BUILTIN-4.1) need no engine. The class state and output builtins
//! (BUILTIN-4.2, BUILTIN-4.3) read and write the [`EngineState`]. The class world builtins
//! (BUILTIN-4.4) need the map, so they are not here: the game's server answers them, and
//! [`MockBuiltins`] does for a program run with no map. Hexen II's table is in [`hexen2`].

mod console;
mod debug;
mod effects;
mod engine_vars;
mod entity;
pub(crate) mod fte;
mod message;
mod numbers;
mod parms;
mod placing;
mod precache;
mod quakeworld;
mod vkquake;

use message::LONG_BYTES;
use parms::{PARM0, read_parm_edictnum, write_return_vector};
pub use quakeworld::INLINE_MODEL_PREFIX;

use qc_edict::EdictNumber;
use qc_edict::system::{SysField, SysGlobal};
use qc_progs::{Game, Progs};
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Builtins, Context, ErrorKind, Machine, RunError, WatchChange};

use crate::engine_state::{
    BUILTIN_CHECKCLIENT_INTERVAL, BUILTIN_FL_FLY, BUILTIN_FL_NOTARGET, BUILTIN_FL_ONGROUND,
    BUILTIN_FL_SWIM, EngineProfile, EngineState, Precache, Unimplemented,
};
use crate::error::{BuiltinError, FatalError, RuntimeError};
use crate::fte::Fault;
use crate::fte::value::Values;
use crate::math;

mod hexen2;
mod mock;
pub use fte::Span;
pub use mock::MockBuiltins;

/// The builtins that need no map, and the engine state they read and write.
///
/// The game's server holds one and answers the builtins that need the map itself. Here a call of
/// one of those fails as an unimplemented builtin (BUILTIN-1.2).
#[derive(Clone, Debug)]
pub struct BaseBuiltins {
    engine: EngineState,
}

impl Default for BaseBuiltins {
    fn default() -> Self {
        Self {
            engine: EngineState::new("test", 0, 1),
        }
    }
}

impl BaseBuiltins {
    /// The builtins over the engine state `engine`.
    pub const fn with_engine(engine: EngineState) -> Self {
        Self { engine }
    }

    /// The engine state the builtins read and write.
    pub const fn engine(&self) -> &EngineState {
        &self.engine
    }

    /// The engine state, to change.
    pub const fn engine_mut(&mut self) -> &mut EngineState {
        &mut self.engine
    }

    /// Dispatches one builtin, returning a [`BuiltinError`] the caller maps to a [`RunError`].
    fn dispatch(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // QW-3.2: the game decides the table; a profile only extends Quake's.
        match context.machine_view().edicts().layout().game() {
            Game::QuakeWorld => {
                return match self.quake_world_builtin(number, context) {
                    Some(result) => result,
                    None => self.shared_builtin(number, context),
                };
            }
            // H2-4.1: Hexen II's table, which keeps id's builtin where it is id's.
            Game::Hexen2 => {
                return match self.hexen2_builtin(number, context) {
                    Some(result) => result,
                    None => self.shared_builtin(number, context),
                };
            }
            Game::Quake => {}
        }
        if self.engine.profile == EngineProfile::VkQuake
            && let Some(result) = self.vkquake_extension(number, context)
        {
            return result;
        }
        self.shared_builtin(number, context)
    }

    /// The builtin `number` of the table Quake and QuakeWorld share, id's `pr_builtin`, with a
    /// gap or an unported number as `PF_Fixme` (BUILTIN-1.2).
    fn shared_builtin(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        match number {
            // --- class pure: math and strings (BUILTIN-6, BUILTIN-7) ---
            1 => self.b_makevectors(context),
            7 => self.b_random(context),
            9 => self.b_normalize(context),
            12 => self.b_vlen(context),
            13 => self.b_vectoyaw(context),
            51 => self.b_vectoangles(context),
            36 => self.b_rint(context),
            37 => self.b_floor(context),
            38 => self.b_ceil(context),
            43 => self.b_fabs(context),
            26 => self.b_ftos(context),
            27 => self.b_vtos(context),
            // --- class pure: entities (BUILTIN-8) ---
            14 => self.b_spawn(context),
            15 => self.b_remove(context),
            18 => self.b_find(context),
            22 => self.b_findradius(context),
            47 => self.b_nextent(context),
            78 => self.b_setspawnparms(context),
            // --- class state: placing (BUILTIN-9) ---
            2 => self.b_setorigin(context),
            3 => self.b_setmodel(context),
            4 => self.b_setsize(context),
            // --- class state: precaching (BUILTIN-10) ---
            19 | 76 => self.b_precache(context, Precache::Sound),
            20 | 75 => self.b_precache(context, Precache::Model),
            68 | 77 => self.b_precache_file(context),
            // --- class output: printing, commands (BUILTIN-11) ---
            23 => self.b_bprint(context),
            24 => self.b_sprint(context),
            73 => self.b_centerprint(context),
            25 => self.b_dprint(context),
            21 => self.b_stuffcmd(context),
            46 => self.b_localcmd(context),
            70 => self.b_changelevel(context),
            45 => self.b_cvar(context),
            72 => self.b_cvar_set(context),
            // --- class output: sounds, particles, lightstyles, statics (BUILTIN-12) ---
            8 => self.b_sound(context),
            74 => self.b_ambientsound(context),
            48 => self.b_particle(context),
            35 => self.b_lightstyle(context),
            69 => self.b_makestatic(context),
            // --- class output: network messages (BUILTIN-13) ---
            // WriteByte, WriteChar, WriteShort, WriteLong, WriteCoord, WriteAngle.
            52 | 53 => self.b_write(context, 1),
            57 => self.b_write(context, self.engine.profile.angle_bytes()),
            56 => self.b_write(context, self.engine.profile.coord_bytes()),
            54 => self.b_write(context, 2),
            55 => self.b_write(context, LONG_BYTES),
            58 => self.b_write_string(context),
            59 => self.b_write_entity(context),
            // --- class pure: errors and debugging (BUILTIN-16) ---
            6 => Err(BuiltinError::from(FatalError::BreakStatement)),
            10 => self.b_error(context),
            11 => self.b_objerror(context),
            // coredump, eprint: console only; eprint's e goes through NUM_FOR_EDICT (BUILTIN-16.5).
            28 => Ok(()),
            31 => read_parm_edictnum(context, PARM0).map(|_| ()),
            29 => self.b_traceon(context),
            30 => self.b_traceoff(context),
            // 49 ChangeYaw is a pure movement builtin handled with movement.
            49 => self.b_changeyaw(context),
            // A number with no builtin is a PF_Fixme gap (BUILTIN-1.2); vkQuake's names the
            // number and the function (BUILTIN-18.2). The compiler differential has it do
            // nothing and return 0 (DIFF-12.26).
            _ => self.fixme(number, context),
        }
    }

    /// `PF_Fixme`, a table entry with no builtin (BUILTIN-1.2); vkQuake's names the number and
    /// the function (BUILTIN-18.2). The compiler differential has it do nothing and return 0
    /// (DIFF-12.26).
    fn fixme(&self, number: u32, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        match (self.engine.unimplemented, self.engine.profile) {
            (Unimplemented::ReturnsZero, _) => {
                write_return_vector(context, [0.0; qc_types::PROGS_VECTOR_SLOTS])
            }
            (Unimplemented::Error, EngineProfile::Id | EngineProfile::Fteqw) => {
                Err(BuiltinError::from(RuntimeError::Unimplemented))
            }
            (Unimplemented::Error, EngineProfile::VkQuake) => {
                Err(BuiltinError::from(RuntimeError::UnimplementedBuiltin {
                    number,
                    name: called_name(context),
                }))
            }
        }
    }
}

impl Builtins for BaseBuiltins {
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        if self.engine.profile == EngineProfile::Fteqw {
            return self.fte_call(number, context);
        }
        self.dispatch(number, context)
            .map_err(|error| to_run_error(context, error))
    }

    /// The engine profile's builtin numbers (VM-14.7, BUILTIN-18.1).
    fn limit(&self, game: qc_progs::Game) -> Option<u32> {
        self.engine.profile.builtin_limit(game)
    }

    /// The text of the engine-allocated string `value`, or `None` (EDICT-13.1,
    /// EDICT-13.3). `EngineState` keeps engine strings by their negative value (`mapname`,
    /// `netname`, the world's `model`, the `ftos`/`vtos` buffer); the VM's string opcodes
    /// resolve a value outside the string table through this (VM-7.3, PROGS-11.6).
    fn engine_string(&self, value: i32) -> Option<&[u8]> {
        self.engine.strings.text(value)
    }

    /// The engine's `rand()`, the draw `random` takes (DIFF-6.2), for Hexen II's `RAND` opcodes
    /// (H2-3.7).
    fn rand(&mut self) -> Option<u32> {
        Some(self.engine.rng.next_rand())
    }

    fn engine_buffer(&mut self, value: i32) -> Option<&mut Vec<u8>> {
        self.engine.strings.buffer(value)
    }

    fn run_ended(&mut self, machine: &Machine) {
        self.engine.strings.collect(machine);
    }

    fn watched(&mut self, machine: &mut Machine, progs: &Progs<'_>, change: &WatchChange) {
        Values {
            machine,
            progs,
            engine: &mut self.engine,
        }
        .print_change(change);
    }
}

/// The name of the function the current `CALL` statement called, as vkQuake's `PF_Fixme` reads
/// it (BUILTIN-18.2): the function in the global the statement's first operand names; empty
/// when there is none.
fn called_name(context: &Context<'_, '_>) -> String {
    let machine = context.machine_view();
    let progs = context.progs();
    let name = machine
        .statement(progs, machine.current_statement())
        .and_then(|statement| machine.global(statement.a).ok())
        .and_then(|function| usize::try_from(function.as_i32()).ok())
        .and_then(|index| progs.functions().get(index))
        .and_then(|function| progs.string(function.s_name));
    String::from_utf8_lossy(name.unwrap_or_default()).into_owned()
}

/// Turns a [`BuiltinError`] into the [`RunError`] the VM carries (BUILTIN-3, DIFF-8.2).
///
/// Each kind keeps its class, with its verbatim message (the trace compares the bytes, DIFF-6.6,
/// DIFF-8.2): a runtime error, and an engine-only builtin (BUILTIN-4.4), become
/// [`ErrorKind::Builtin`], which resets the call depth (BUILTIN-3.1, VM-19.1); a host error
/// becomes [`ErrorKind::Host`], which keeps it (BUILTIN-3.2, DIFF-8.4); a fatal error becomes
/// [`ErrorKind::Fatal`], after which a host runs no shutdown (BUILTIN-3.3, DIFF-8.6).
fn to_run_error(context: &Context<'_, '_>, error: BuiltinError) -> RunError {
    let kind = match error {
        BuiltinError::Host(message) => ErrorKind::Host { message },
        BuiltinError::Fatal(fatal) => ErrorKind::Fatal {
            message: fatal.to_string(),
        },
        BuiltinError::Runtime(runtime) => ErrorKind::Builtin {
            message: runtime.to_string(),
        },
        BuiltinError::Nested(error) => return error,
        BuiltinError::Fte(Fault::Run(error)) => ErrorKind::Builtin {
            message: error.to_string(),
        },
        BuiltinError::Fte(Fault::Abort(error)) => ErrorKind::Host {
            message: error.to_string(),
        },
    };
    context.run_error(kind)
}
