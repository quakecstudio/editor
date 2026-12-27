// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_setorigin, PF_setsize, PF_setmodel, PF_traceline, PF_droptofloor, PF_walkmove, PF_checkbottom, PF_pointcontents
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Free
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/pr_cmds.c, PF_finalefinished, PF_CheckPlayerEXFlags, PF_walkpathtogoal, PF_Fixme

//! The server's builtins: `qc-builtins`' for the engine state it keeps, and the world builtins
//! on this crate's collision (WORLD-8) and movement (MOVE).

use qc_builtins::mock::EngineProfile;
use std::collections::BTreeMap;
use std::rc::Rc;

use qc_builtins::info::InfoTable;
use qc_builtins::mock::{
    BUILTIN_CHECKCLIENT_INTERVAL, BUILTIN_FL_NOTARGET, ModelBounds, Overflow, Precache,
};
use qc_builtins::userinfo::ClientSlot;
use qc_builtins::{INLINE_MODEL_PREFIX, MockBuiltins, MockEngine};
use qc_edict::EdictNumber;
use qc_edict::system::SystemDefs;
use qc_progs::{Game, Progs, QW_LIMIT_MAX_CLIENTS};
use qc_types::{EntityRef, PROGS_OFS_RETURN, Slot, ofs_parm};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Builtins, Context, ErrorKind, Machine, RunError, ServerState};
use qs_bsp::{Bsp, BspLoader, Submodel};
use qs_mdl::mdl::{IdLimits, MdlRules};
use qs_mdl::{Mdl, Sprite};

use crate::collision::{
    Body, Collision, CollisionError, Host, MoveKind, Outline, Solid, Trace, link_edict, sv_move,
};
use crate::debug::{Debugger, Watch};
use crate::host_commands::atoi;
use crate::messages::hexen2::{ChannelSound, Particles};
use crate::messages::{BIT_MASK, BYTE_SHIFT};
use crate::messages::{SVC_CENTERPRINT, SVC_PRINT, ServerMessages, Vis, WRITE_BYTE, WRITE_ENTITY};
use crate::physics::MoveType;
use crate::physics::Sound;
use crate::physics::quakeworld::QuakeWorldServer;
use crate::protocol::EntAlpha;
use crate::rerelease::{BuiltinTable, RRE_NUM_BUILTINS};
use crate::settings::Setting;
use crate::world::Tracer;
use crate::{HALF, POINT};
use qs_units::{Axis, Bounds, Vec3};

/// `setorigin`.
const SETORIGIN: u32 = 2;
/// `setmodel`.
const SETMODEL: u32 = 3;
/// `setsize`.
const SETSIZE: u32 = 4;
/// `spawn`.
const SPAWN: u32 = 14;
/// `remove`.
const REMOVE: u32 = 15;
/// `traceline`.
const TRACELINE: u32 = 16;
/// `checkclient`, builtin 17 (WORLD-8.7).
const CHECKCLIENT: u32 = 17;
/// `aim`, builtin 44 (WORLD-8.8).
const AIM: u32 = 44;
/// `DAMAGE_AIM` (`WinQuake/server.h`): what `aim` aims at (WORLD-8.8).
const DAMAGE_AIM: f32 = 2.0;
/// Hexen II's `DAMAGE_YES`, what its `aim` aims at (H2-14.8).
const H2_DAMAGE_YES: f32 = 1.0;
/// `precache_model`.
const PRECACHE_MODEL: u32 = 20;
/// `walkmove`.
const WALKMOVE: u32 = 32;
/// `droptofloor`.
const DROPTOFLOOR: u32 = 34;
/// `checkbottom`.
const CHECKBOTTOM: u32 = 40;
/// `pointcontents`.
const POINTCONTENTS: u32 = 41;
/// `movetogoal`.
const MOVETOGOAL: u32 = 67;
/// `makestatic`.
const MAKESTATIC: u32 = 69;
/// `sound` (BUILTIN-12.1).
pub(crate) const SOUND: u32 = 8;
/// `stuffcmd` (BUILTIN-11.4).
pub(crate) const STUFFCMD: u32 = 21;
/// `bprint` (BUILTIN-11.1).
pub(crate) const BPRINT: u32 = 23;
/// `sprint` (BUILTIN-11.2).
pub(crate) const SPRINT: u32 = 24;
/// `lightstyle` (BUILTIN-12.6).
pub(crate) const LIGHTSTYLE: u32 = 35;
/// `particle` (BUILTIN-12.5).
const PARTICLE: u32 = 48;
/// `PF_aim`: the start's height above the origin and the straight trace's length (WORLD-8.8).
const AIM_EYE: f32 = 20.0;
const AIM_RANGE: f32 = 2048.0;
/// A builtin's parameters, `OFS_PARM0` to `OFS_PARM5`, by number.
pub(crate) const PARM0: u16 = 0;
pub(crate) const PARM1: u16 = 1;
pub(crate) const PARM2: u16 = 2;
pub(crate) const PARM3: u16 = 3;
pub(crate) const PARM4: u16 = 4;
pub(crate) const PARM5: u16 = 5;
/// `centerprint` (BUILTIN-11.2).
pub(crate) const CENTERPRINT: u32 = 73;
/// `dprint`, a console print, which a user command's redirect sends its client (QW-13.2).
pub(crate) const DPRINT: u32 = 25;
/// `logfrag`, QuakeWorld's (QW-20.1).
const LOGFRAG: u32 = 79;
/// `multicast`, QuakeWorld's (QW-3.10).
pub(crate) const MULTICAST: u32 = 82;
/// `ambientsound` (BUILTIN-12.4).
pub(crate) const AMBIENTSOUND: u32 = 74;
/// `cvar_set`.
const CVAR_SET: u32 = 72;
/// `setspawnparms` (BUILTIN-8.7).
const SETSPAWNPARMS: u32 = 78;
/// vkQuake's `dropclient`, `spawnclient` and `clienttype` (BUILTIN-18.46, BUILTIN-18.45,
/// BUILTIN-18.20).
const DROPCLIENT: u32 = 453;
const SPAWNCLIENT: u32 = 454;
const CLIENTTYPE: u32 = 455;
/// `precache_model2`.
const PRECACHE_MODEL2: u32 = 75;
/// Hexen II's `precache_model3`, `precache_model4`, `precache_puzzle_model` and
/// `setpuzzlemodel` (H2-4.8, H2-4.27).
const H2_PRECACHE_MODEL3: u32 = 97;
const H2_PRECACHE_MODEL4: u32 = 102;
const H2_PRECACHE_PUZZLE_MODEL: u32 = 90;
const H2_SETPUZZLEMODEL: u32 = 87;
/// Hexen II's `SpawnTemp` (H2-5.3).
const H2_SPAWN_TEMP: u32 = 93;
/// Hexen II's `setclass` (H2-4.16, H2-29.3).
const H2_SETCLASS: u32 = 66;
/// `end[2] -= 256` in `PF_droptofloor` (WORLD-8.5).
const DROP_DEPTH: f32 = 256.0;
/// `FL_ONGROUND`.
pub(crate) const FL_ONGROUND: i32 = 512;

/// Reads a model file the progs precaches, such as `maps/b_bh25.bsp`.
pub type ModelFiles = Rc<dyn Fn(&str) -> Option<Vec<u8>>>;

/// The builtins a world runs its progs with.
#[derive(Clone)]
pub struct SimBuiltins {
    /// The engine state builtins read and write, and every builtin but the world's.
    pub(crate) mock: MockBuiltins,
    /// The world's collision.
    pub(crate) collision: Collision,
    /// The sounds the server started, oldest first (PHYS-4.4, PHYS-5.1).
    pub(crate) sounds: Vec<Sound>,
    /// The messages to the client (NET-1 to NET-5).
    pub(crate) messages: ServerMessages,
    /// id's table, or the rerelease's with its builtins 79 to 92 (RRE-4.2).
    pub(crate) table: BuiltinTable,
    /// The debugger, the frames' runs' observer when a host debugs (WORLD-9).
    pub(crate) debugger: Option<Debugger>,
    /// The recorder of a firing, lent to the frames' runs' observer as the debugger is
    /// (FIRE-2).
    pub(crate) tracer: Option<Tracer>,
    /// The statements each function has run since `profile` last printed, id's
    /// `dfunction_t.profile` (PHYS-13.7).
    pub(crate) profile: Vec<u64>,
    /// The wall time the frames' runs of QuakeC have taken, for the QuakeC time benchmark
    /// (P3-29, ENG-17): measured, never read by the simulation.
    pub(crate) qc_time: std::time::Duration,
    /// Whether the server is paused, `sv.paused` (PHYS-11.8).
    pub(crate) paused: bool,
    /// The players' edicts that a `kill` had die or begin again since it was last asked of each, and
    /// where each was then, [`PLAYER_FEET`](crate::PLAYER_FEET) over its feet whatever its game.
    pub(crate) killed: BTreeMap<usize, Vec3>,
    /// The PVS of the client `checkclient` chose last, id's `checkpvs`.
    checkpvs: Vec<u8>,
    pub(crate) files: ModelFiles,
    /// What the host's console printed since it was taken, `Con_Printf` (PHYS-13).
    pub(crate) console_out: Vec<u8>,
    /// Whether a saved game was read into the world, `sv.loadgame` (PHYS-10.5).
    pub(crate) loaded: bool,
    /// QuakeWorld's server clocks and movement settings (QW-5, QW-6), unread under Quake's.
    pub(crate) quakeworld: QuakeWorldServer,
}

impl SimBuiltins {
    /// The builtins of the map `map`, named `name`, with its brush models' bounds for
    /// `setmodel` (WORLD-8.2), reading other models with `files`, and the server's `messages`.
    pub(crate) fn new(
        engine: MockEngine,
        name: &str,
        map: &Bsp<'_>,
        files: ModelFiles,
        table: BuiltinTable,
        messages: ServerMessages,
    ) -> Self {
        let mut mock = MockBuiltins::with_engine(engine);
        mock.engine_mut()
            .model_bounds
            .extend(brush_model_bounds(name, map));
        Self {
            mock,
            collision: Collision::new(map),
            sounds: Vec::new(),
            messages,
            table,
            debugger: None,
            tracer: None,
            profile: Vec::new(),
            qc_time: std::time::Duration::ZERO,
            paused: false,
            killed: BTreeMap::new(),
            checkpvs: Vec::new(),
            files,
            console_out: Vec::new(),
            loaded: false,
            quakeworld: QuakeWorldServer::default(),
        }
    }

    /// QuakeWorld's `SV_FlushSignon` (QW-3.10): the mock's, and the bytes' new signon buffer
    /// when it moved to one.
    ///
    /// # Errors
    ///
    /// The mock's, when the eighth buffer would be needed.
    pub(crate) fn flush_quake_world_signon(&mut self) -> Result<(), Overflow> {
        let before = self.mock.engine().buffers.extra_signon_buffers;
        self.mock.engine_mut().flush_quake_world_signon()?;
        if self.mock.engine().buffers.extra_signon_buffers != before {
            self.messages.quake_world.next_signon();
        }
        Ok(())
    }

    /// The map `name`'s collision, PVS and brush model bounds made again from `bsp`, a new
    /// build of it (BRIDGE-4.15): the world model index 1 and each `*n` at its place in the
    /// model precache list, each other BSP of the list at its own index again; no edict is
    /// linked.
    pub(crate) fn swap_map(&mut self, name: &str, bsp: &Bsp<'_>, game: Game) {
        let engine = self.mock.engine();
        // The other BSPs are not the map's: their hulls are kept, not read again.
        self.collision = Collision::rebuilt(
            bsp,
            |submodel| engine.precache_index(Precache::Model, &submodel.name()),
            &self.collision,
        );
        let world = format!("maps/{name}.bsp");
        self.messages.vis = Vis::new(bsp, game);
        // QW-7.5: the new build's checksums are the ones `prespawn` checks.
        match game {
            Game::QuakeWorld => {
                self.quakeworld.map_checksums = bsp.map_checksums();
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.checkpvs.clear();
        let bounds = &mut self.mock.engine_mut().model_bounds;
        bounds.retain(|(key, _)| *key != world && Submodel::parse(key).is_none());
        bounds.extend(brush_model_bounds(name, bsp));
    }

    /// A builtin that may add a model to the precache list, then the model it added loaded
    /// (WORLD-8.2, H2-10.5).
    fn precache_model(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), RunError> {
        let game = Vm::Builtin(context).machine_view().edicts().layout().game();
        let before = self.mock.engine().model_precache.len();
        self.mock.call(number, context)?;
        // A name not precached before is the new last entry.
        if let Some(name) = self.mock.engine().model_precache.get(before).cloned() {
            self.loaded(before, &name, game);
        }
        Ok(())
    }

    /// Hexen II's builtins that load a model (H2-10.5), `None` for the others: every one that
    /// precaches, and `setpuzzlemodel`, whose model's bounds are read before it sizes the
    /// entity. A name the call cannot read is left to the mock to refuse.
    fn hexen2_model(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), RunError>> {
        match number {
            PRECACHE_MODEL
            | PRECACHE_MODEL2
            | H2_PRECACHE_MODEL3
            | H2_PRECACHE_MODEL4
            | H2_PRECACHE_PUZZLE_MODEL => Some(self.precache_model(number, context)),
            H2_SETPUZZLEMODEL => {
                if let Ok(name) = self.mock.hexen2_puzzle_model(context)
                    && self
                        .mock
                        .engine()
                        .precache_index(Precache::Model, &name)
                        .is_none()
                {
                    self.load_bounds(&name, Game::Hexen2);
                }
                Some(self.mock.call(number, context))
            }
            _ => None,
        }
    }

    /// The model just precached as model index `index`, `name`: a BSP is loaded for its hulls
    /// and bounds, a sprite for its bounds, and under Hexen II an alias model for its bounds
    /// (H2-10.5); under the others an alias model has the mock's (WORLD-8.2).
    fn loaded(&mut self, index: usize, name: &str, game: Game) {
        if name.ends_with(".bsp") {
            let Some(bytes) = (self.files)(name) else {
                return;
            };
            // H2-10.1: in the map's format.
            let format = self.collision.format();
            let Ok(bsp) = Bsp::read_format(&bytes, BspLoader::default(), format, &[]) else {
                return;
            };
            self.collision.add_brush(index, &bsp);
            if let Some(model) = bsp.models.first() {
                self.push_bounds(
                    name,
                    ModelBounds {
                        mins: model.mins,
                        maxs: model.maxs,
                    },
                );
            }
        } else {
            self.load_bounds(name, game);
        }
    }

    /// The bounds of the model `name` that is not a BSP: a sprite's (WORLD-8.2), and under
    /// Hexen II an alias model's (H2-10.5); a model whose file is missing or unreadable keeps
    /// the mock's.
    fn load_bounds(&mut self, name: &str, game: Game) {
        let bounds = if name.ends_with(".spr") {
            (self.files)(name)
                .and_then(|bytes| Sprite::read(&bytes).ok().map(|s| s.bounds()))
                .map(|(mins, maxs)| (mins.map(f32_of), maxs.map(f32_of)))
        } else if name.ends_with(".mdl") {
            match game {
                Game::Hexen2 => (self.files)(name).and_then(|bytes| {
                    Mdl::read_for(&bytes, IdLimits::Unchecked, MdlRules::Hexen2)
                        .ok()
                        .map(|mdl| mdl.hexen2_bounds())
                }),
                Game::Quake | Game::QuakeWorld => None,
            }
        } else {
            None
        };
        if let Some((mins, maxs)) = bounds {
            self.push_bounds(name, ModelBounds { mins, maxs });
        }
    }

    /// Keeps `mins` and `maxs` as the bounds `setmodel` gives the model `name`.
    fn push_bounds(&mut self, name: &str, bounds: ModelBounds) {
        self.mock
            .engine_mut()
            .model_bounds
            .push((name.to_owned(), bounds));
    }

    /// Hexen II's builtins whose bytes are not Quake's (H2-13.16, H2-13.17), `None` for the
    /// others: the mock runs each, and its bytes follow when the mock's buffer grew, as
    /// Quake's do (NET-5.1).
    fn hexen2_message(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), RunError>> {
        if !matches!(
            number,
            SOUND
                | AMBIENTSOUND
                | H2_LIGHTSTYLESTATIC
                | H2_PARTICLE2
                | H2_PLAQUE_DRAW
                | H2_RAIN_GO
                | H2_PARTICLEEXPLOSION
                | H2_PARTICLE3
                | H2_PARTICLE4
                | H2_STARTEFFECT
                | H2_ENDEFFECT
                | H2_WHITE_FLASH
                | H2_UPDATESOUNDPOS
                | H2_STOPSOUND
        ) {
            return None;
        }
        let before = self.mock.engine().buffers;
        if let Err(error) = self.mock.call(number, context) {
            return Some(Err(error));
        }
        let after = self.mock.engine().buffers;
        let mut call = SimCall::new(context, self);
        let unreliable = after.unreliable > before.unreliable;
        match number {
            SOUND if unreliable => call.hexen2_sound(),
            H2_STOPSOUND if unreliable => call.hexen2_channel_sound_call(ChannelSound::Stop),
            H2_UPDATESOUNDPOS if unreliable => {
                call.hexen2_channel_sound_call(ChannelSound::Position);
            }
            H2_PARTICLE2 if unreliable => call.hexen2_particles(Particles::Box),
            H2_PARTICLE3 if unreliable => call.hexen2_particles(Particles::Cube),
            H2_PARTICLE4 if unreliable => call.hexen2_particles(Particles::Ball),
            // These are always written: a full buffer is the mock's error.
            H2_RAIN_GO => call.hexen2_rain(),
            H2_PARTICLEEXPLOSION => call.hexen2_particle_explosion(),
            H2_WHITE_FLASH => call.hexen2_white_flash(),
            H2_ENDEFFECT if after.reliable > before.reliable => call.hexen2_end_effect(),
            AMBIENTSOUND if after.signon > before.signon => call.hexen2_ambientsound(),
            H2_LIGHTSTYLESTATIC => call.hexen2_lightstyle_static(),
            // A MSG_ONE write is not counted by the mock: mirror it on success.
            H2_PLAQUE_DRAW => call.hexen2_plaque(),
            H2_STARTEFFECT => return Some(call.hexen2_start_effect()),
            _ => {}
        }
        Some(Ok(()))
    }

    /// QuakeSpasm's builtins 79 to 92 (RRE-4.2): `finaleFinished`, `CheckPlayerEXFlags` and
    /// `walkpathtogoal` return 0, `localsound` sends its sound (RRE-2.1), and the rest are
    /// `PF_Fixme`'s "unimplemented builtin".
    fn rerelease_call(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), RunError> {
        let mut call = SimCall::new(context, self);
        match number {
            FINALE_FINISHED | CHECK_PLAYER_EX_FLAGS | WALK_PATH_TO_GOAL => call.set_return(0.0),
            LOCALSOUND => call.local_sound(),
            _ => Err(call.context.run_error(ErrorKind::Builtin {
                message: "unimplemented builtin".to_owned(),
            })),
        }
    }
}

/// The bounds `setmodel` reads for the map `name`'s models in `bsp` (WORLD-8.2): the world as
/// `maps/<name>.bsp`, then each brush model as `*n`.
fn brush_model_bounds(name: &str, bsp: &Bsp<'_>) -> Vec<(String, ModelBounds)> {
    bsp.models
        .iter()
        .enumerate()
        .map(|(n, model)| {
            let key = if n == 0 {
                format!("maps/{name}.bsp")
            } else {
                format!("*{n}")
            };
            let bounds = ModelBounds {
                mins: model.mins,
                maxs: model.maxs,
            };
            (key, bounds)
        })
        .collect()
}

/// An `i32` bound as the float the model stores.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec WORLD-8.2: a sprite's bounds are small ints id stores as floats"
)]
const fn f32_of(value: i32) -> f32 {
    value as f32
}

/// Hexen II's message builtins whose bytes are not Quake's (H2-4, H2-13.16, H2-13.17):
/// `lightstylestatic`, `particle2`, `plaque_draw`, `rain_go`, `particleexplosion`,
/// `particle3`, `particle4`, `starteffect`, `endeffect`, `doWhiteFlash`, `UpdateSoundPos` and
/// `StopSound`.
const H2_LIGHTSTYLESTATIC: u32 = 5;
const H2_PARTICLE2: u32 = 42;
const H2_PLAQUE_DRAW: u32 = 79;
const H2_RAIN_GO: u32 = 80;
const H2_PARTICLEEXPLOSION: u32 = 81;
const H2_PARTICLE3: u32 = 85;
const H2_PARTICLE4: u32 = 86;
const H2_STARTEFFECT: u32 = 88;
const H2_ENDEFFECT: u32 = 89;
const H2_WHITE_FLASH: u32 = 104;
const H2_UPDATESOUNDPOS: u32 = 105;
const H2_STOPSOUND: u32 = 106;
/// Hexen II's `tracearea` (H2-14.7).
const H2_TRACEAREA: u32 = 33;
/// Hexen II's `movestep` (H2-14.6).
const H2_MOVESTEP: u32 = 82;

/// `finaleFinished`, the first of the rerelease's builtins (RRE-4.2).
const FINALE_FINISHED: u32 = 79;
/// `localsound` (RRE-2.1).
const LOCALSOUND: u32 = 80;
/// `CheckPlayerEXFlags` (RRE-4.2).
const CHECK_PLAYER_EX_FLAGS: u32 = 90;
/// `walkpathtogoal` (RRE-4.2).
const WALK_PATH_TO_GOAL: u32 = 91;

impl Builtins for SimBuiltins {
    fn limit(&self, game: qc_progs::Game) -> Option<u32> {
        match self.table {
            BuiltinTable::Id => self.mock.limit(game),
            BuiltinTable::Rerelease => Some(RRE_NUM_BUILTINS),
        }
    }

    /// The engine's `rand()`, which `random` draws from too (H2-3.7).
    fn rand(&mut self) -> Option<u32> {
        self.mock.rand()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match over the builtins the world intercepts reads best whole"
    )]
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        if self.table == BuiltinTable::Rerelease && number >= FINALE_FINISHED {
            return self.rerelease_call(number, context);
        }
        // QW-3.9: QuakeWorld's message builtins write to its own buffers and clients, which
        // Quake's message mirrors do not model: the mock checks and counts them, and what they
        // send each client is sized after (QW-13.3, QW-13.4).
        let game = Vm::Builtin(context).machine_view().edicts().layout().game();
        let quake_world = match game {
            Game::QuakeWorld => true,
            Game::Quake | Game::Hexen2 => false,
        };
        // QW-9.9: a serverinfo setting's change, which the mock counts, is written.
        if quake_world && number == CVAR_SET {
            let before = self.mock.engine().buffers.reliable;
            self.mock.call(number, context)?;
            let mut call = SimCall::new(context, self);
            let key = call.string_text(call.context.parm_raw(PARM0));
            let value = call.string_text(call.context.parm_raw(PARM1));
            call.serverinfo_change_quakeworld(&key, &value, before);
            return Ok(());
        }
        // QW-20.1: the mock reads the parameters; the server keeps the frag.
        if quake_world && number == LOGFRAG {
            self.mock.call(number, context)?;
            return SimCall::new(context, self).logfrag();
        }
        if quake_world
            && matches!(
                number,
                SOUND
                    | AMBIENTSOUND
                    | PARTICLE
                    | LIGHTSTYLE
                    | BPRINT
                    | SPRINT
                    | CENTERPRINT
                    | STUFFCMD
                    | DPRINT
                    | MULTICAST
                    | WRITE_BYTE..=WRITE_ENTITY
            )
        {
            let signon = self.mock.engine().buffers.signon;
            self.mock.call(number, context)?;
            return SimCall::new(context, self).quake_world_message(number, signon);
        }
        let hexen2 = match game {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        if hexen2 && let Some(result) = self.hexen2_message(number, context) {
            return result;
        }
        if hexen2 && let Some(result) = self.hexen2_model(number, context) {
            return result;
        }
        // H2-29.3: the mock sets the edict's class; the server's slot takes it and is told.
        if hexen2 && number == H2_SETCLASS {
            self.mock.call(number, context)?;
            SimCall::new(context, self).hexen2_setclass();
            return Ok(());
        }
        match number {
            // WORLD-8.1: the mock sets the fields; the world links.
            SETORIGIN | SETSIZE => {
                self.mock.call(number, context)?;
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                SimCall::new(context, self).link(ent, false)
            }
            SETMODEL => {
                self.mock.call(number, context)?;
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                SimCall::new(context, self).link_set_model(ent)
            }
            // QW-2.2: ED_Alloc unlinks an edict it steps on; any other edict it takes is free,
            // which ED_Free left unlinked, so unlinking the edict spawn returns is always right.
            // H2-5.2: ED_Alloc_Temp frees the temporary edict it takes over, which unlinks it.
            SPAWN | H2_SPAWN_TEMP if number == SPAWN || hexen2 => {
                self.mock.call(number, context)?;
                let view = Vm::Builtin(context);
                let value = view
                    .machine_view()
                    .global(i32::from(PROGS_OFS_RETURN))
                    .map_or(0, Slot::as_i32);
                if let Some(ent) = view
                    .machine_view()
                    .edicts()
                    .edict_number(EntityRef::from_bits(value))
                {
                    self.collision.unlink(ent.index());
                }
                Ok(())
            }
            // WORLD-8.3: ED_Free unlinks; H2-4.3: Hexen II's remove refuses the world and the
            // clients, which ED_Free never sees and stay linked.
            REMOVE => {
                self.mock.call(number, context)?;
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                let freed = Vm::Builtin(context)
                    .machine_view()
                    .edicts()
                    .is_free(EdictNumber::new(ent))
                    == Some(true);
                if freed {
                    self.collision.unlink(ent);
                    // NET-6.8: ED_Free resets the alpha.
                    self.messages.set_alpha(ent, EntAlpha::DEFAULT);
                }
                Ok(())
            }
            MAKESTATIC => {
                // NET-5.1: the static's bytes are read before the mock frees the edict.
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                let mut call = SimCall::new(context, self);
                let bytes = match call.game() {
                    Game::QuakeWorld => call.static_bytes_quakeworld(ent)?,
                    Game::Hexen2 => call.hexen2_static_bytes()?,
                    Game::Quake => call.static_bytes()?,
                };
                let before = self.mock.engine().buffers.signon;
                self.mock.call(number, context)?;
                if self.mock.engine().buffers.signon != before {
                    if quake_world {
                        SimCall::new(context, self).signon_write_quakeworld(&bytes);
                    } else {
                        self.messages.signon.write_bytes(&bytes);
                    }
                }
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                self.collision.unlink(ent);
                self.messages.set_alpha(ent, EntAlpha::DEFAULT);
                Ok(())
            }
            PRECACHE_MODEL | PRECACHE_MODEL2 => self.precache_model(number, context),
            // NET-5.1: the bytes of the builtins that write to the client, beside the
            // mock's counts; a buffer that did not grow had the write dropped or refused.
            SOUND => {
                let before = self.mock.engine().buffers.unreliable;
                self.mock.call(number, context)?;
                if self.mock.engine().buffers.unreliable > before {
                    SimCall::new(context, self).mirror_sound();
                }
                Ok(())
            }
            AMBIENTSOUND => {
                let before = self.mock.engine().buffers.signon;
                self.mock.call(number, context)?;
                if self.mock.engine().buffers.signon > before {
                    SimCall::new(context, self).mirror_ambientsound();
                }
                Ok(())
            }
            PARTICLE => {
                let before = self.mock.engine().buffers.unreliable;
                self.mock.call(number, context)?;
                if self.mock.engine().buffers.unreliable > before {
                    SimCall::new(context, self).mirror_particle();
                }
                Ok(())
            }
            LIGHTSTYLE => {
                self.mock.call(number, context)?;
                SimCall::new(context, self).mirror_lightstyle();
                Ok(())
            }
            BPRINT => {
                self.mock.call(number, context)?;
                SimCall::new(context, self).mirror_bprint();
                Ok(())
            }
            SPRINT => {
                self.mock.call(number, context)?;
                SimCall::new(context, self).mirror_client_print(SVC_PRINT);
                Ok(())
            }
            CENTERPRINT => {
                self.mock.call(number, context)?;
                SimCall::new(context, self).mirror_client_print(SVC_CENTERPRINT);
                Ok(())
            }
            STUFFCMD => {
                self.mock.call(number, context)?;
                SimCall::new(context, self).mirror_stuffcmd();
                Ok(())
            }
            WRITE_BYTE..=WRITE_ENTITY => {
                let before = self.mock.engine().buffers;
                self.mock.call(number, context)?;
                // A MSG_ONE write is not counted by the mock: mirror it on success.
                let to = float_to_int(Vm::Builtin(context).parm_float(PARM0));
                if to == 1 || self.mock.engine().buffers != before {
                    SimCall::new(context, self).mirror_write(number);
                }
                Ok(())
            }
            SETSPAWNPARMS => {
                self.mock.call(number, context)?;
                SimCall::new(context, self).set_spawn_parms();
                Ok(())
            }
            // BUILTIN-18.45, BUILTIN-18.46: the bot builtins act on the world's slots, under
            // vkQuake's profile, whose table reaches them.
            SPAWNCLIENT if self.mock.engine().profile == EngineProfile::VkQuake => {
                SimCall::new(context, self).spawn_client()
            }
            DROPCLIENT if self.mock.engine().profile == EngineProfile::VkQuake => {
                SimCall::new(context, self).drop_client_builtin()
            }
            CLIENTTYPE => {
                self.mock.call(number, context)?;
                SimCall::new(context, self).mark_bot_type()
            }
            TRACELINE => SimCall::new(context, self).traceline(),
            H2_TRACEAREA if hexen2 => SimCall::new(context, self).hexen2_tracearea(),
            H2_MOVESTEP if hexen2 => SimCall::new(context, self).hexen2_movestep(),
            CHECKCLIENT => SimCall::new(context, self).checkclient(),
            AIM => SimCall::new(context, self).aim(),
            DROPTOFLOOR => SimCall::new(context, self).droptofloor(),
            WALKMOVE => SimCall::new(context, self).walkmove(),
            MOVETOGOAL => SimCall::new(context, self).move_to_goal(),
            CHECKBOTTOM => {
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                let mut call = SimCall::new(context, self);
                let bottom = call.bottom(ent)?;
                call.set_return(if bottom { 1.0 } else { 0.0 })
            }
            POINTCONTENTS => {
                let p = Vm::Builtin(context).parm_vector(PARM0);
                let mut call = SimCall::new(context, self);
                let contents = call.point_contents(Vec3::from(p))?;
                call.set_return(f32::from(i16::try_from(contents).unwrap_or(i16::MIN)))
            }
            _ => self.mock.call(number, context),
        }
    }

    fn engine_string(&self, value: i32) -> Option<&[u8]> {
        self.mock.engine_string(value)
    }
}

/// The VM a call runs on: a builtin's context, whose runs nest in the caller's, or the
/// machine itself, at the top of a server frame.
pub(crate) enum Vm<'c, 'a, 'p> {
    /// Inside a builtin.
    Builtin(&'c mut Context<'a, 'p>),
    /// In the server frame, between runs.
    Frame {
        machine: &'c mut Machine,
        progs: &'c Progs<'p>,
    },
}

impl Vm<'_, '_, '_> {
    pub(crate) fn machine_view(&self) -> &Machine {
        match self {
            Self::Builtin(context) => context.machine_view(),
            Self::Frame { machine, .. } => machine,
        }
    }

    pub(crate) fn machine(&mut self) -> &mut Machine {
        match self {
            Self::Builtin(context) => context.machine(),
            Self::Frame { machine, .. } => machine,
        }
    }

    pub(crate) fn progs(&self) -> &Progs<'_> {
        match self {
            Self::Builtin(context) => context.progs(),
            Self::Frame { progs, .. } => progs,
        }
    }

    /// `PR_ExecuteProgram (function)`: nested in a builtin, or a run of its own in the frame.
    pub(crate) fn execute_program(
        &mut self,
        sim: &mut SimBuiltins,
        function: i32,
    ) -> Result<(), RunError> {
        match self {
            Self::Builtin(context) => context.execute_program(sim, function),
            Self::Frame { machine, progs } => {
                // WORLD-9.6, PHYS-13.7: the debugger, when there is one, and the profile counts
                // watch the run; they are lent so the builtins and they are not borrowed twice.
                let mut debugger = sim.debugger.take();
                let mut profile = core::mem::take(&mut sim.profile);
                // FIRE-2.2: the recorder of a firing, when there is one, is lent with them.
                let mut tracer = sim.tracer.take();
                if let Some(tracer) = &mut tracer {
                    tracer.begin_run(machine);
                }
                let mut watch = Watch {
                    debugger: debugger.as_mut(),
                    profile: &mut profile,
                    tracer: tracer.as_mut(),
                    progs,
                };
                let start = std::time::Instant::now();
                let outcome =
                    machine.execute_program(progs, ServerState::Active, sim, &mut watch, function);
                sim.qc_time = sim.qc_time.saturating_add(start.elapsed());
                if let Some(tracer) = &mut tracer {
                    tracer.end_run(machine);
                }
                sim.tracer = tracer;
                sim.debugger = debugger;
                sim.profile = profile;
                outcome
            }
        }
    }

    /// An error the engine raises, with the current stack inside a builtin.
    pub(crate) fn run_error(&self, kind: ErrorKind) -> RunError {
        match self {
            Self::Builtin(context) => context.run_error(kind),
            Self::Frame { .. } => RunError {
                kind,
                function: 0,
                statement: -1,
                trace: Vec::new(),
            },
        }
    }

    /// Parameter `n`, `G_INT (OFS_PARMn)`'s slot.
    fn parm(&self, n: u16) -> Slot {
        ofs_parm(n)
            .and_then(|slot| self.machine_view().global(i32::from(slot)).ok())
            .unwrap_or(Slot::from_i32(0))
    }

    /// Parameter `n`'s raw bits.
    pub(crate) fn parm_raw(&self, n: u16) -> i32 {
        self.parm(n).as_i32()
    }

    /// Parameter `n` as a float, `G_FLOAT`.
    pub(crate) fn parm_float(&self, n: u16) -> f32 {
        self.parm(n).as_f32()
    }

    /// Parameter `n` as a vector, `G_VECTOR`.
    pub(crate) fn parm_vector(&self, n: u16) -> [f32; 3] {
        let first = ofs_parm(n).map_or(0, i32::from);
        [0, 1, 2].map(|i| {
            self.machine_view()
                .global(first.saturating_add(i))
                .map_or(0.0, Slot::as_f32)
        })
    }

    /// Parameter `n` as an edict, `G_EDICT`: an error for a value that is not one.
    pub(crate) fn parm_edict(&self, n: u16) -> Result<usize, RunError> {
        let value = self.parm(n).as_i32();
        self.machine_view()
            .edicts()
            .edict_number(EntityRef::from_bits(value))
            .map(EdictNumber::index)
            .ok_or_else(|| {
                self.run_error(ErrorKind::Builtin {
                    message: "invalid entity".to_owned(),
                })
            })
    }
}

/// One call into the server: the VM and the server's builtins, which together answer the
/// world's queries (`Host`).
pub(crate) struct SimCall<'c, 'a, 'p> {
    pub(crate) context: Vm<'c, 'a, 'p>,
    pub(crate) sim: &'c mut SimBuiltins,
}

impl<'c, 'a, 'p> SimCall<'c, 'a, 'p> {
    pub(crate) fn new(context: &'c mut Context<'a, 'p>, sim: &'c mut SimBuiltins) -> Self {
        Self {
            context: Vm::Builtin(context),
            sim,
        }
    }

    /// A call at the top of a server frame.
    pub(crate) fn frame(
        machine: &'c mut Machine,
        progs: &'c Progs<'p>,
        sim: &'c mut SimBuiltins,
    ) -> Self {
        Self {
            context: Vm::Frame { machine, progs },
            sim,
        }
    }

    /// A world error as the run's error: id's `Sys_Error`, or the error a touch raised.
    pub(crate) fn error(&self, error: CollisionError) -> RunError {
        match error {
            CollisionError::Touch(run) => *run,
            other => self.context.run_error(ErrorKind::Fatal {
                message: other.to_string(),
            }),
        }
    }

    /// `SV_LinkEdict (ent, touch)`.
    pub(crate) fn link(&mut self, ent: usize, touch: bool) -> Result<(), RunError> {
        link_edict(self, ent, touch).map_err(|e| self.error(e))
    }

    /// `SV_Move`, ignoring `pass`.
    pub(crate) fn trace(
        &self,
        line: (Vec3, Vec3, Vec3, Vec3),
        kind: MoveKind,
        pass: usize,
    ) -> Result<Trace, RunError> {
        sv_move(self, line, kind, Some(pass)).map_err(|e| self.error(e))
    }

    // ---- fields and globals ----

    pub(crate) fn float(&self, n: usize, name: &str) -> f32 {
        field(&self.context, n, name).map_or(0.0, Slot::as_f32)
    }

    /// A vector field: a position, a velocity, a direction or a size.
    pub(crate) fn vector(&self, n: usize, name: &str) -> Vec3 {
        Vec3::from(self.field_triple(n, name))
    }

    /// An angles field, pitch, yaw and roll: `angles`, `avelocity`, `punchangle` or `v_angle`.
    pub(crate) fn angles(&self, n: usize, name: &str) -> [f32; 3] {
        self.field_triple(n, name)
    }

    /// The three floats of a vector field, 0 for a field the progs does not have.
    fn field_triple(&self, n: usize, name: &str) -> [f32; 3] {
        let Some(first) = field_slot(self.defs(), name) else {
            return Vec3::ZERO.get();
        };
        let edicts = self.context.machine_view().edicts();
        [0, 1, 2].map(|i| {
            edicts
                .field(EdictNumber::new(n), first.saturating_add(i))
                .map_or(0.0, Slot::as_f32)
        })
    }

    /// The system definitions of the progs' game, where its system globals and fields are
    /// (QW-1.5).
    pub(crate) fn defs(&self) -> SystemDefs {
        self.context.machine_view().edicts().layout().system_defs()
    }

    /// The game whose progs runs (QW-1).
    pub(crate) fn game(&self) -> Game {
        self.context.machine_view().edicts().layout().game()
    }

    /// `setmodel`'s link (WORLD-8.1): Quake's links the edict, QuakeWorld's only when the model
    /// is inline, `*n` (QW-3.6).
    fn link_set_model(&mut self, ent: usize) -> Result<(), RunError> {
        let inline =
            self.string_text(self.entity_raw(ent, "model")).first() == Some(&INLINE_MODEL_PREFIX);
        match self.game() {
            Game::QuakeWorld if !inline => Ok(()),
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => self.link(ent, false),
        }
    }

    /// `SV_PointContents`: the contents of `p` in the world's hull 0, a current read as water
    /// in Quake's (WORLD-2.2) and as itself in QuakeWorld's (QW-6.7).
    pub(crate) fn point_contents(&self, p: Vec3) -> Result<i32, RunError> {
        let contents = match self.game() {
            Game::Quake | Game::Hexen2 => self.sim.collision.point_contents(p),
            Game::QuakeWorld => self.sim.collision.true_point_contents(p),
        };
        contents.map_err(|e| self.error(e))
    }

    /// A field's value as an int: a function, a string or an entity value.
    pub(crate) fn entity_raw(&self, n: usize, name: &str) -> i32 {
        field(&self.context, n, name).map_or(0, Slot::as_i32)
    }

    /// Field `name` of the progs, not of the system set, when the progs has one:
    /// `GetEdictFieldValue` (PHYS-6.4).
    pub(crate) fn progs_field(&self, n: usize, name: &str) -> Option<Slot> {
        let def = self.context.progs().ed_find_field(name.as_bytes())?;
        let slot = usize::try_from(def.ofs).ok()?;
        self.context
            .machine_view()
            .edicts()
            .field(EdictNumber::new(n), slot)
    }

    /// The edict an entity field names, id's `PROG_TO_EDICT`; the world for any value that
    /// is not an edict.
    pub(crate) fn entity(&self, n: usize, name: &str) -> usize {
        let value = field(&self.context, n, name).map_or(0, Slot::as_i32);
        self.edict_of(value)
    }

    pub(crate) fn edict_of(&self, value: i32) -> usize {
        self.context
            .machine_view()
            .edicts()
            .edict_number(EntityRef::from_bits(value))
            .map_or(0, EdictNumber::index)
    }

    pub(crate) fn value_of(&self, n: usize) -> i32 {
        let size = self.context.machine_view().edicts().layout().edict_size();
        i32::try_from(n)
            .ok()
            .and_then(|n| n.checked_mul(size))
            .unwrap_or(0)
    }

    pub(crate) fn set_float(&mut self, n: usize, name: &str, value: f32) {
        let Some(slot) = field_slot(self.defs(), name) else {
            return;
        };
        // A slot past the edict's fields is not written.
        let _written = self.context.machine().edicts_mut().set_field(
            EdictNumber::new(n),
            slot,
            Slot::from_f32(value),
        );
    }

    /// Sets a vector field: a position, a velocity, a direction or a size.
    pub(crate) fn set_vector(&mut self, n: usize, name: &str, value: Vec3) {
        self.set_field_triple(n, name, value.get());
    }

    /// Sets an angles field, pitch, yaw and roll.
    pub(crate) fn set_angles(&mut self, n: usize, name: &str, value: [f32; 3]) {
        self.set_field_triple(n, name, value);
    }

    fn set_field_triple(&mut self, n: usize, name: &str, value: [f32; 3]) {
        let Some(first) = field_slot(self.defs(), name) else {
            return;
        };
        let edicts = self.context.machine().edicts_mut();
        for (i, v) in value.into_iter().enumerate() {
            // A slot past the edict's fields is not written.
            let _written = edicts.set_field(
                EdictNumber::new(n),
                first.saturating_add(i),
                Slot::from_f32(v),
            );
        }
    }

    /// Sets a field to a raw value: a string, function or entity value.
    pub(crate) fn set_entity_raw(&mut self, n: usize, name: &str, value: i32) {
        let Some(slot) = field_slot(self.defs(), name) else {
            return;
        };
        // A slot past the edict's fields is not written.
        let _written = self.context.machine().edicts_mut().set_field(
            EdictNumber::new(n),
            slot,
            Slot::from_i32(value),
        );
    }

    pub(crate) fn set_entity(&mut self, n: usize, name: &str, ent: usize) {
        let value = self.value_of(ent);
        let Some(slot) = field_slot(self.defs(), name) else {
            return;
        };
        // A slot past the edict's fields is not written.
        let _written = self.context.machine().edicts_mut().set_field(
            EdictNumber::new(n),
            slot,
            Slot::from_i32(value),
        );
    }

    /// `(int)flags`.
    pub(crate) fn flags(&self, n: usize) -> i32 {
        float_to_int(self.float(n, "flags"))
    }

    pub(crate) fn set_flags(&mut self, n: usize, flags: i32) {
        self.set_float(n, "flags", int_to_float(flags));
    }

    pub(crate) fn global(&self, name: &str) -> Slot {
        self.defs()
            .global_by_name(name)
            .and_then(|v| i32::try_from(v.slot).ok())
            .and_then(|slot| self.context.machine_view().global(slot).ok())
            .unwrap_or(Slot::from_i32(0))
    }

    pub(crate) fn set_global(&mut self, name: &str, value: Slot) {
        if let Some(slot) = self
            .defs()
            .global_by_name(name)
            .and_then(|v| i32::try_from(v.slot).ok())
            && self.context.machine().set_global(slot, value).is_err()
        {
            // A system global of a progs that loaded is always in range.
        }
    }

    /// The value of the server setting `setting` (PHYS-12.2).
    pub(crate) fn setting(&self, setting: Setting) -> f32 {
        self.sim
            .mock
            .engine()
            .cvars
            .value(setting.name())
            .unwrap_or(0.0)
    }

    /// The edict `self` names.
    pub(crate) fn self_edict(&self) -> usize {
        self.edict_of(self.global("self").as_i32())
    }

    pub(crate) fn set_return(&mut self, value: f32) -> Result<(), RunError> {
        if self
            .context
            .machine()
            .set_global(i32::from(PROGS_OFS_RETURN), Slot::from_f32(value))
            .is_err()
        {
            // OFS_RETURN is always a global.
        }
        Ok(())
    }

    /// One draw of the engine's random source, id's `rand()`.
    pub(crate) fn rand(&mut self) -> u32 {
        self.sim.mock.engine_mut().rng.next_rand()
    }

    // ---- the world builtins (WORLD-8) ----

    /// `PF_traceline` (WORLD-8.4, BUILTIN-14.1, BUILTIN-14.2), with Hexen II's `hull` 0
    /// (H2-14.1).
    fn traceline(&mut self) -> Result<(), RunError> {
        let v1 = Vec3::from(self.context.parm_vector(PARM0));
        let v2 = Vec3::from(self.context.parm_vector(PARM1));
        let kind = MoveKind::from_int(float_to_int(self.context.parm_float(PARM2)), self.game());
        let pass = self.context.parm_edict(PARM3)?;
        let trace =
            self.hull_cleared(pass, |call| call.trace((v1, POINT, POINT, v2), kind, pass))?;
        self.set_trace_globals(&trace);
        Ok(())
    }

    /// Hexen II's `PF_tracearea (v1, v2, mins, maxs, nomonsters, forent)` (H2-14.7): the box
    /// traced with `forent`'s `hull` 0 (H2-14.1), into the trace globals.
    fn hexen2_tracearea(&mut self) -> Result<(), RunError> {
        let [v1, v2, mins, maxs] =
            [PARM0, PARM1, PARM2, PARM3].map(|parm| Vec3::from(self.context.parm_vector(parm)));
        let kind = MoveKind::from_int(float_to_int(self.context.parm_float(PARM4)), Game::Hexen2);
        let ent = self.context.parm_edict(PARM5)?;
        let trace = self.hull_cleared(ent, |call| call.trace((v1, mins, maxs, v2), kind, ent))?;
        self.set_trace_globals(&trace);
        Ok(())
    }

    /// Runs `f` with edict `ent`'s `hull` 0, put back after, in Hexen II, so its traces clip
    /// the world with the hull their box picks (H2-14.1, H2-13.14); elsewhere `f` alone.
    pub(crate) fn hull_cleared<T>(
        &mut self,
        ent: usize,
        f: impl FnOnce(&mut Self) -> Result<T, RunError>,
    ) -> Result<T, RunError> {
        match self.game() {
            Game::Quake | Game::QuakeWorld => {
                return f(self);
            }
            Game::Hexen2 => {}
        }
        let hull = self.float(ent, "hull");
        self.set_float(ent, "hull", 0.0);
        let result = f(self);
        self.set_float(ent, "hull", hull);
        result
    }

    /// `trace` into the trace globals, `PF_traceline`'s tail (WORLD-8.4), Hexen II's
    /// `PR_SetTrace` and `set_move_trace` (H2-14.3).
    pub(crate) fn set_trace_globals(&mut self, trace: &Trace) {
        let truth = |b: bool| Slot::from_f32(if b { 1.0 } else { 0.0 });
        self.set_global("trace_allsolid", truth(trace.allsolid));
        self.set_global("trace_startsolid", truth(trace.startsolid));
        self.set_global("trace_fraction", Slot::from_f32(trace.fraction));
        self.set_global("trace_inwater", truth(trace.inwater));
        self.set_global("trace_inopen", truth(trace.inopen));
        self.set_global_vector("trace_endpos", trace.endpos);
        self.set_global_vector("trace_plane_normal", trace.plane.normal);
        self.set_global("trace_plane_dist", Slot::from_f32(trace.plane.dist));
        let ent = self.value_of(trace.ent.unwrap_or(0));
        self.set_global("trace_ent", Slot::from_i32(ent));
    }

    /// Returns the int `value`, as `G_INT(OFS_RETURN)` does.
    pub(crate) fn set_return_int(&mut self, value: i32) -> Result<(), RunError> {
        if self
            .context
            .machine()
            .set_global(i32::from(PROGS_OFS_RETURN), Slot::from_i32(value))
            .is_err()
        {
            // OFS_RETURN is always a global.
        }
        Ok(())
    }

    /// `PF_checkclient` (WORLD-8.7, BUILTIN-14.3): the client `self` might see, or the world.
    fn checkclient(&mut self) -> Result<(), RunError> {
        let clock = self.clock();
        let state = self.sim.mock.engine().checkclient;
        if clock - state.last_check_time >= BUILTIN_CHECKCLIENT_INTERVAL {
            let chosen = self.new_check_client(state.last_check);
            let check = &mut self.sim.mock.engine_mut().checkclient;
            check.last_check = chosen;
            check.last_check_time = clock;
        }
        let chosen = usize::try_from(self.sim.mock.engine().checkclient.last_check).unwrap_or(0);
        if self.is_free(chosen) || self.float(chosen, "health") <= 0.0 {
            return self.set_return_entity(0);
        }
        // "if current entity can't possibly see the check entity, return 0": the leaf at
        // self's eye, numbered from the first after leaf 0, must be in the stored PVS.
        let me = self.self_edict();
        let view = self.eye(me);
        let visible = self
            .sim
            .messages
            .vis
            .point_in_leaf(view)
            .and_then(|leaf| leaf.checked_sub(1))
            .is_some_and(|l| {
                self.sim
                    .checkpvs
                    .get(l >> BYTE_SHIFT)
                    .is_some_and(|byte| byte & (1 << (l & BIT_MASK)) != 0)
            });
        self.set_return_entity(if visible { chosen } else { 0 })
    }

    /// `PF_aim (ent, speed)` (WORLD-8.8): `v_forward`, or the direction toward the edict to
    /// `DAMAGE_AIM` closest to it within `sv_aim`'s cone that a straight line from 20 above
    /// `ent`'s origin reaches. Hexen II's is `aim (ent, shot_org, speed)` (H2-14.8).
    #[expect(
        clippy::float_cmp,
        reason = "spec WORLD-8.8: id compares takedamage and team exactly as floats"
    )]
    fn aim(&mut self) -> Result<(), RunError> {
        let ent = self.context.parm_edict(PARM0)?;
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        // H2-14.8: Hexen II shoots from its second argument.
        let shot = if hexen2 {
            Vec3::from(self.context.parm_vector(PARM1))
        } else {
            self.vector(ent, "origin")
        };
        let mut start = shot;
        start[Axis::Z] += AIM_EYE;
        let forward = self.global_vector("v_forward");
        // QW-3.9: QuakeWorld's "noaim option", a client below slot 32 whose userinfo's `noaim`
        // is above 0, `if (i>0 && i<MAX_CLIENTS)`, aims straight ahead.
        if match self.game() {
            Game::QuakeWorld => ent < QW_LIMIT_MAX_CLIENTS,
            Game::Quake | Game::Hexen2 => false,
        } && let Some(slot) = ent.checked_sub(1)
        {
            let engine = self.sim.mock.engine_mut();
            let noaim = engine
                .cvars
                .info_mut()
                .value_for_key(InfoTable::User(ClientSlot::new(slot)), b"noaim");
            engine.sync_info_buffers();
            if atoi(noaim.text()) > 0 {
                return self.set_return_vector(forward);
            }
        }
        let end = start.scaled_add(AIM_RANGE, forward);
        // "try sending a trace straight"
        let teamplay = if hexen2 {
            float_to_int(self.setting(Setting::Teamplay)) != 0
        } else {
            self.setting(Setting::Teamplay) != 0.0
        };
        let aimed = if hexen2 { H2_DAMAGE_YES } else { DAMAGE_AIM };
        let team = self.float(ent, "team");
        let line = (start, POINT, POINT, end);
        let trace = self.hull_cleared(ent, |call| call.trace(line, MoveKind::Normal, ent))?;
        if let Some(hit) = trace.ent
            && self.float(hit, "takedamage") == aimed
            && (!teamplay || team <= 0.0 || team != self.float(hit, "team"))
        {
            return self.set_return_vector(forward);
        }
        // "try all possible entities"
        let mut bestdist = self.setting(Setting::Aim);
        let mut bestent = None;
        let edicts = self.context.machine_view().edicts().num_edicts();
        for check in 1..edicts {
            if self.float(check, "takedamage") != aimed || check == ent {
                continue;
            }
            // "don't aim at teammate"
            if teamplay && team > 0.0 && team == self.float(check, "team") {
                continue;
            }
            let origin = self.vector(check, "origin");
            let mins = self.vector(check, "mins");
            let maxs = self.vector(check, "maxs");
            // `origin[j] + 0.5*(mins[j] + maxs[j])`, in double (PHYS-9.7's rule).
            let mut end = Vec3::ZERO;
            for axis in Axis::ALL {
                let (o, lo, hi) = (origin[axis], mins[axis], maxs[axis]);
                end[axis] = double_to_float(f64::from(o) + f64::from(HALF) * f64::from(lo + hi));
            }
            let (dir, _) = (end - start).normalize();
            let dist = dir.dot(forward);
            // "to far to turn"
            if dist < bestdist {
                continue;
            }
            let line = (start, POINT, POINT, end);
            let trace = self.hull_cleared(ent, |call| call.trace(line, MoveKind::Normal, ent))?;
            if trace.ent == Some(check) {
                bestdist = dist;
                bestent = Some(check);
            }
        }
        let Some(best) = bestent else {
            return self.set_return_vector(forward);
        };
        let mut to = self.vector(best, "origin");
        let from = if hexen2 {
            // "move the point to the middle of the victim model", in double.
            let top = self.vector(best, "maxs").z();
            to[Axis::Z] = double_to_float(f64::from(to.z()) + f64::from(HALF) * f64::from(top));
            shot
        } else {
            self.vector(ent, "origin")
        };
        let dir = to - from;
        let dist = dir.dot(forward);
        let mut end = forward * dist;
        end[Axis::Z] = dir.z();
        let (end, _) = end.normalize();
        self.set_return_vector(end)
    }

    /// The system global vector `name`.
    fn global_vector(&self, name: &str) -> Vec3 {
        let Some(first) = self
            .defs()
            .global_by_name(name)
            .and_then(|v| i32::try_from(v.slot).ok())
        else {
            return Vec3::ZERO;
        };
        Vec3::from(core::array::from_fn(|i| {
            let slot = first.saturating_add(i32::try_from(i).unwrap_or(0));
            self.context
                .machine_view()
                .global(slot)
                .map_or(0.0, Slot::as_f32)
        }))
    }

    /// Returns the vector `value`.
    fn set_return_vector(&mut self, value: Vec3) -> Result<(), RunError> {
        for (i, v) in (0..).zip(value.get()) {
            if self
                .context
                .machine()
                .set_global(
                    i32::from(PROGS_OFS_RETURN).saturating_add(i),
                    Slot::from_f32(v),
                )
                .is_err()
            {
                // OFS_RETURN's three slots are always globals.
            }
        }
        Ok(())
    }

    /// `PF_newcheckclient` (WORLD-8.7): from after `check`, the next client edict that is not
    /// free, has health above 0 and no `FL_NOTARGET`, or `check` itself when none other does;
    /// its PVS is stored.
    fn new_check_client(&mut self, check: i32) -> i32 {
        // QW-3.9: QuakeWorld's cycle is over all of its client slots, `MAX_CLIENTS`.
        let maxclients =
            i32::try_from(self.context.machine_view().edicts().client_slots()).unwrap_or(1);
        let check = check.max(1).min(maxclients);
        let mut i = if check == maxclients {
            1
        } else {
            check.saturating_add(1)
        };
        loop {
            if i == maxclients.saturating_add(1) {
                i = 1;
            }
            if i == check {
                break;
            }
            let n = usize::try_from(i).unwrap_or(0);
            let skip = self.is_free(n)
                || self.float(n, "health") <= 0.0
                || self.flags(n) & BUILTIN_FL_NOTARGET != 0;
            if !skip {
                break;
            }
            i = i.saturating_add(1);
        }
        let n = usize::try_from(i).unwrap_or(0);
        let org = self.eye(n);
        // A point in no leaf, where id stops the engine, or a PVS that does not read, sees
        // nothing.
        let vis = &self.sim.messages.vis;
        self.sim.checkpvs = vis
            .point_in_leaf(org)
            .and_then(|leaf| vis.leaf_row(leaf))
            .unwrap_or_default();
        i
    }

    /// Edict `n`'s `origin + view_ofs`.
    fn eye(&self, n: usize) -> Vec3 {
        self.vector(n, "origin") + self.vector(n, "view_ofs")
    }

    /// Returns the entity value of edict `n`.
    pub(crate) fn set_return_entity(&mut self, n: usize) -> Result<(), RunError> {
        let value = self.value_of(n);
        if self
            .context
            .machine()
            .set_global(i32::from(PROGS_OFS_RETURN), Slot::from_i32(value))
            .is_err()
        {
            // OFS_RETURN is always a global.
        }
        Ok(())
    }

    pub(crate) fn set_global_vector(&mut self, name: &str, value: Vec3) {
        if let Some(first) = self
            .defs()
            .global_by_name(name)
            .and_then(|v| i32::try_from(v.slot).ok())
        {
            for (i, v) in (0..).zip(value.get()) {
                if self
                    .context
                    .machine()
                    .set_global(first.saturating_add(i), Slot::from_f32(v))
                    .is_err()
                {
                    // A system global of a progs that loaded is always in range.
                }
            }
        }
    }

    /// `PF_droptofloor` (WORLD-8.5, BUILTIN-15.3).
    fn droptofloor(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let origin = self.vector(ent, "origin");
        let end = origin.with_z(origin.z() - DROP_DEPTH);
        let line = (
            origin,
            self.vector(ent, "mins"),
            self.vector(ent, "maxs"),
            end,
        );
        let trace = self.trace(line, MoveKind::Normal, ent)?;
        #[expect(
            clippy::float_cmp,
            reason = "spec WORLD-8.5: id tests trace.fraction == 1"
        )]
        let missed = trace.fraction == 1.0;
        if missed || trace.allsolid {
            return self.set_return(0.0);
        }
        self.set_vector(ent, "origin", trace.endpos);
        self.link(ent, false)?;
        let flags = self.flags(ent) | FL_ONGROUND;
        self.set_flags(ent, flags);
        self.set_entity(ent, "groundentity", trace.ent.unwrap_or(0));
        self.set_return(1.0)
    }
}

impl Host for SimCall<'_, '_, '_> {
    fn collision(&self) -> &Collision {
        &self.sim.collision
    }

    fn collision_mut(&mut self) -> &mut Collision {
        &mut self.sim.collision
    }

    fn body(&self, n: usize) -> Option<Body> {
        let edicts = self.context.machine_view().edicts();
        let free = edicts.is_free(EdictNumber::new(n))?;
        // WORLD-1.4: id tests `movetype == MOVETYPE_PUSH`.
        let pusher = self.movetype(n) == MoveType::Push;
        Some(Body {
            free,
            solid: Solid::from_float(self.float(n, "solid")),
            pusher,
            modelindex: self.float(n, "modelindex"),
            origin: self.vector(n, "origin"),
            bounds: Bounds::new(self.vector(n, "mins"), self.vector(n, "maxs")),
            abs: Bounds::new(self.vector(n, "absmin"), self.vector(n, "absmax")),
            size: self.vector(n, "size"),
            flags: self.flags(n),
            owner: Some(self.entity(n, "owner")),
            touch: field(&self.context, n, "touch").map_or(0, Slot::as_i32),
            angles: self.angles(n, "angles"),
            hull: self.float(n, "hull"),
            spawnflags: self.float(n, "spawnflags"),
        })
    }

    fn outline(&self, n: usize) -> Option<Outline> {
        let edicts = self.context.machine_view().edicts();
        edicts.is_free(EdictNumber::new(n))?;
        Some(Outline {
            solid: Solid::from_float(self.float(n, "solid")),
            abs: Bounds::new(self.vector(n, "absmin"), self.vector(n, "absmax")),
        })
    }

    fn classname(&self, n: usize) -> String {
        let value = field(&self.context, n, "classname").map_or(0, Slot::as_i32);
        String::from_utf8_lossy(&self.string_text(value)).into_owned()
    }

    fn set_abs(&mut self, n: usize, abs: Bounds) {
        self.set_vector(n, "absmin", abs.mins());
        self.set_vector(n, "absmax", abs.maxs());
    }

    fn touch(&mut self, trigger: usize, other: usize) -> Result<(), CollisionError> {
        let function = field(&self.context, trigger, "touch").map_or(0, Slot::as_i32);
        let old_self = self.global("self");
        let old_other = self.global("other");
        let trigger_value = self.value_of(trigger);
        let other_value = self.value_of(other);
        self.set_global("self", Slot::from_i32(trigger_value));
        self.set_global("other", Slot::from_i32(other_value));
        let time = double_to_float(self.sim.mock.engine().clock);
        self.set_global("time", Slot::from_f32(time));
        let result = self.context.execute_program(self.sim, function);
        self.set_global("self", old_self);
        self.set_global("other", old_other);
        result.map_err(|e| CollisionError::Touch(Box::new(e)))
    }
}

/// The slot of the system field `name` in `defs` (EDICT-3.1), `None` when the game has no such
/// field, as QuakeWorld has no `punchangle` (QW-1.5).
pub(crate) fn field_slot(defs: SystemDefs, name: &str) -> Option<usize> {
    defs.field_by_name(name).map(|var| var.slot)
}

fn field(vm: &Vm<'_, '_, '_>, n: usize, name: &str) -> Option<Slot> {
    let edicts = vm.machine_view().edicts();
    let slot = field_slot(edicts.layout().system_defs(), name)?;
    edicts.field(EdictNumber::new(n), slot)
}
