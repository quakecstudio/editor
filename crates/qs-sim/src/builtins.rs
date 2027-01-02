// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_setorigin, PF_setsize, PF_setmodel, PF_traceline, PF_droptofloor, PF_walkmove, PF_checkbottom, PF_pointcontents
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Free
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/pr_cmds.c, PF_finalefinished, PF_CheckPlayerEXFlags, PF_walkpathtogoal, PF_Fixme

//! What happens when the QuakeC program calls a builtin. `qc-builtins` answers the ones that need
//! no map. The ones that need the world's collision (WORLD-8), a monster's movement (MOVE) or a
//! client are answered here, and the ones that send a message have its bytes written.

use qc_builtins::engine_state::{
    BUILTIN_CHECKCLIENT_INTERVAL, BUILTIN_FL_NOTARGET, ModelBounds, Precache,
};
use qc_builtins::fte::Function;
use qc_builtins::info::InfoTable;
use qc_builtins::math;
use qc_builtins::table::{
    BPRINT, CENTERPRINT, CHECK_PLAYER_EX_FLAGS, FINALE_FINISHED, LOCALSOUND, SPRINT,
    WALK_PATH_TO_GOAL,
};
use qc_builtins::userinfo::ClientSlot;
use qc_builtins::{BaseBuiltins, FteHost, INLINE_MODEL_PREFIX, Triggers};
use qc_edict::EdictNumber;
use qc_progs::{Game, Progs, QW_LIMIT_MAX_CLIENTS};
use qc_types::{EntityRef, PROGS_OFS_RETURN, Slot};
use qc_vm::convert::{double_to_float, float_to_int};
use qc_vm::{Builtins, Context, ErrorKind, Machine, RunError, WatchChange};
use qs_bsp::{Bsp, BspLoader};
use qs_mdl::mdl::{IdLimits, MdlRules};
use qs_mdl::{Mdl, SpriteFile};
use qs_units::{Axis, Vec3};

use crate::clients::{ClientId, SlotKind, Watched};
use crate::collision::{MoveFlags, MoveKind};
use crate::messages::hexen2::{ChannelSound, Particles};
use crate::messages::{WRITE_BYTE, WRITE_ENTITY};
use crate::protocol::EntAlpha;
use crate::protocol::{SVC_CENTERPRINT, SVC_PRINT};
use crate::rerelease::{BuiltinTable, RRE_NUM_BUILTINS};
use crate::server::{FL_ONGROUND, Server, ServerCall, Vm};
use crate::settings::Setting;
use crate::user_commands::atoi;
use crate::{HALF, POINT};

/// `setorigin`.
const SETORIGIN: u32 = 2;
/// `setmodel`.
pub(crate) const SETMODEL: u32 = 3;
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
pub(crate) const PRECACHE_MODEL: u32 = 20;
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
pub(crate) const MAKESTATIC: u32 = 69;
/// `sound` (BUILTIN-12.1).
pub(crate) const SOUND: u32 = 8;
/// `stuffcmd` (BUILTIN-11.4).
pub(crate) const STUFFCMD: u32 = 21;
/// `lightstyle` (BUILTIN-12.6).
pub(crate) const LIGHTSTYLE: u32 = 35;
/// `particle` (BUILTIN-12.5).
const PARTICLE: u32 = 48;
/// `PF_aim`: the start's height above the origin and the straight trace's length (WORLD-8.8).
const AIM_EYE: f32 = 20.0;
const AIM_RANGE: f32 = 2048.0;
/// A builtin's parameters, `OFS_PARM0` to `OFS_PARM7`, by number.
pub(crate) const PARM0: u16 = 0;
pub(crate) const PARM1: u16 = 1;
pub(crate) const PARM2: u16 = 2;
pub(crate) const PARM3: u16 = 3;
pub(crate) const PARM4: u16 = 4;
pub(crate) const PARM5: u16 = 5;
pub(crate) const PARM6: u16 = 6;
pub(crate) const PARM7: u16 = 7;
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
/// vkQuake's `clienttype` (BUILTIN-18.20).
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

impl Server {
    /// Puts `text` on the console and in `qconsole.log`.
    pub(crate) fn echo(&mut self, text: &[u8]) {
        self.console_out.extend_from_slice(text);
        self.quakeworld.log.echo(&self.quakeworld.files, text);
    }

    /// Answers builtin `number` of the program's own game.
    #[expect(
        clippy::too_many_lines,
        reason = "one match over the builtins the world intercepts reads best whole"
    )]
    pub(crate) fn game_builtin(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), RunError> {
        // QW-3.9: QuakeWorld's message builtins write to its own buffers and clients, which
        // Quake's message mirrors do not model: `qc-builtins` checks and counts them, and what they
        // send each client is sized after (QW-13.3, QW-13.4).
        let game = Vm::Builtin(context).machine_view().edicts().layout().game();
        // On FTEQW a Quake program's number past id's table is a re-release builtin's.
        let on_fteqw = match game {
            Game::Quake => self.builtins.engine().profile.runs_fte_vm(),
            Game::QuakeWorld | Game::Hexen2 => false,
        };
        if number >= FINALE_FINISHED && (on_fteqw || self.table == BuiltinTable::Rerelease) {
            return self.rerelease_call(number, context);
        }
        let quake_world = match game {
            Game::QuakeWorld => true,
            Game::Quake | Game::Hexen2 => false,
        };
        // QW-9.9: a serverinfo setting's change, which `qc-builtins` counts, is written.
        if quake_world && number == CVAR_SET {
            let before = self.builtins.engine().buffers.reliable;
            self.builtins.call(number, context)?;
            let mut call = ServerCall::in_builtin(context, self);
            let key = call.string_text(call.vm.parm_raw(PARM0));
            let value = call.string_text(call.vm.parm_raw(PARM1));
            call.serverinfo_change_quakeworld(&key, &value, before);
            return Ok(());
        }
        // QW-20.1: `qc-builtins` reads the parameters; the server keeps the frag.
        if quake_world && number == LOGFRAG {
            self.builtins.call(number, context)?;
            return ServerCall::in_builtin(context, self).logfrag();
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
            let signon = self.builtins.engine().buffers.signon;
            self.builtins.call(number, context)?;
            return ServerCall::in_builtin(context, self).quake_world_message(number, signon);
        }
        let hexen2 = match game {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        if let Some(result) = self.vkquake_call(number, context) {
            return result;
        }
        if hexen2 && let Some(result) = self.hexen2_message(number, context) {
            return result;
        }
        if hexen2 && let Some(result) = self.hexen2_model(number, context) {
            return result;
        }
        // H2-29.3: `qc-builtins` sets the edict's class; the server's slot takes it and is told.
        if hexen2 && number == H2_SETCLASS {
            self.builtins.call(number, context)?;
            ServerCall::in_builtin(context, self).hexen2_setclass();
            return Ok(());
        }
        match number {
            // WORLD-8.1: `qc-builtins` sets the fields; the world links.
            SETORIGIN | SETSIZE => {
                self.builtins.call(number, context)?;
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                ServerCall::in_builtin(context, self).link(ent)
            }
            SETMODEL => {
                self.builtins.call(number, context)?;
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                ServerCall::in_builtin(context, self).link_set_model(ent)
            }
            // QW-2.2: ED_Alloc unlinks an edict it steps on; any other edict it takes is free,
            // which ED_Free left unlinked, so unlinking the edict spawn returns is always right.
            // H2-5.2: ED_Alloc_Temp frees the temporary edict it takes over, which unlinks it.
            SPAWN | H2_SPAWN_TEMP if number == SPAWN || hexen2 => {
                self.builtins.call(number, context)?;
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
                self.builtins.call(number, context)?;
                self.unlink_freed(context)
            }
            MAKESTATIC => {
                // NET-5.1: the static's bytes are read before `qc-builtins` frees the edict.
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                let mut call = ServerCall::in_builtin(context, self);
                let bytes = match call.game() {
                    Game::QuakeWorld => call.static_bytes_quakeworld(ent)?,
                    Game::Hexen2 => call.hexen2_static_bytes()?,
                    Game::Quake => call.static_bytes()?,
                };
                let before = self.builtins.engine().buffers.signon;
                self.builtins.call(number, context)?;
                if self.builtins.engine().buffers.signon != before {
                    if quake_world {
                        ServerCall::in_builtin(context, self).signon_write_quakeworld(&bytes);
                    } else {
                        self.messages.signon.write_bytes(&bytes);
                    }
                }
                self.unlink_freed(context)
            }
            PRECACHE_MODEL | PRECACHE_MODEL2 => self.precache_model(number, context),
            // NET-5.1: the bytes of the builtins that write to the client, beside the
            // counts `qc-builtins` keeps; a count that did not grow had the write dropped or refused.
            SOUND => {
                let before = self.builtins.engine().buffers.unreliable;
                self.builtins.call(number, context)?;
                if self.builtins.engine().buffers.unreliable > before {
                    ServerCall::in_builtin(context, self).mirror_sound();
                }
                Ok(())
            }
            AMBIENTSOUND => {
                let before = self.builtins.engine().buffers.signon;
                self.builtins.call(number, context)?;
                if self.builtins.engine().buffers.signon > before {
                    ServerCall::in_builtin(context, self).mirror_ambientsound();
                }
                Ok(())
            }
            PARTICLE => {
                let before = self.builtins.engine().buffers.unreliable;
                self.builtins.call(number, context)?;
                if self.builtins.engine().buffers.unreliable > before {
                    ServerCall::in_builtin(context, self).mirror_particle();
                }
                Ok(())
            }
            LIGHTSTYLE => {
                self.builtins.call(number, context)?;
                ServerCall::in_builtin(context, self).mirror_lightstyle();
                Ok(())
            }
            BPRINT => {
                self.builtins.call(number, context)?;
                ServerCall::in_builtin(context, self).mirror_bprint();
                Ok(())
            }
            SPRINT => {
                self.builtins.call(number, context)?;
                ServerCall::in_builtin(context, self).mirror_client_print(SVC_PRINT);
                Ok(())
            }
            CENTERPRINT => {
                self.builtins.call(number, context)?;
                ServerCall::in_builtin(context, self).mirror_client_print(SVC_CENTERPRINT);
                Ok(())
            }
            DPRINT => {
                self.builtins.call(number, context)?;
                let mut call = ServerCall::in_builtin(context, self);
                let text = call.joined_text(0);
                call.con_dprintf(&text)
            }
            STUFFCMD => {
                self.builtins.call(number, context)?;
                ServerCall::in_builtin(context, self).mirror_stuffcmd();
                Ok(())
            }
            WRITE_BYTE..=WRITE_ENTITY => {
                let before = self.builtins.engine().buffers;
                self.builtins.call(number, context)?;
                // A MSG_ONE write is not counted by `qc-builtins`: mirror it on success.
                let to = float_to_int(Vm::Builtin(context).parm_float(PARM0));
                if to == 1 || self.builtins.engine().buffers != before {
                    ServerCall::in_builtin(context, self).mirror_write(number);
                }
                Ok(())
            }
            SETSPAWNPARMS => {
                self.builtins.call(number, context)?;
                ServerCall::in_builtin(context, self).set_spawn_parms();
                Ok(())
            }
            CLIENTTYPE => {
                self.builtins.call(number, context)?;
                ServerCall::in_builtin(context, self).mark_bot_type()
            }
            TRACELINE => ServerCall::in_builtin(context, self).traceline(),
            H2_TRACEAREA if hexen2 => ServerCall::in_builtin(context, self).hexen2_tracearea(),
            H2_MOVESTEP if hexen2 => ServerCall::in_builtin(context, self).hexen2_movestep(),
            CHECKCLIENT => ServerCall::in_builtin(context, self).checkclient(),
            AIM => ServerCall::in_builtin(context, self).aim(),
            DROPTOFLOOR => ServerCall::in_builtin(context, self).droptofloor(),
            WALKMOVE => ServerCall::in_builtin(context, self).walkmove(),
            MOVETOGOAL => ServerCall::in_builtin(context, self).move_to_goal(),
            CHECKBOTTOM => {
                let ent = Vm::Builtin(context).parm_edict(PARM0)?;
                let mut call = ServerCall::in_builtin(context, self);
                let bottom = call.bottom(ent)?;
                call.set_return(if bottom { 1.0 } else { 0.0 })
            }
            POINTCONTENTS => {
                let p = Vm::Builtin(context).parm_vector(PARM0);
                let mut call = ServerCall::in_builtin(context, self);
                let contents = call.point_contents(Vec3::from(p))?;
                call.set_return(f32::from(i16::try_from(contents).unwrap_or(i16::MIN)))
            }
            _ => self.builtins.call(number, context),
        }
    }

    /// A builtin that may add a model to the precache list, then the model it added loaded
    /// (WORLD-8.2, H2-10.5).
    fn precache_model(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), RunError> {
        let game = Vm::Builtin(context).machine_view().edicts().layout().game();
        let before = self.builtins.engine().model_precache.len();
        self.builtins.call(number, context)?;
        // A name not precached before is the new last entry.
        if let Some(name) = self.builtins.engine().model_precache.get(before).cloned() {
            self.loaded(before, &name, game);
        }
        Ok(())
    }

    /// Hexen II's builtins that load a model (H2-10.5), `None` for the others: every one that
    /// precaches, and `setpuzzlemodel`, whose model's bounds are read before it sizes the
    /// entity. A name the call cannot read is left to `qc-builtins` to refuse.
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
                if let Ok(name) = self.builtins.hexen2_puzzle_model(context)
                    && self
                        .builtins
                        .engine()
                        .precache_index(Precache::Model, &name)
                        .is_none()
                {
                    self.load_bounds(&name, Game::Hexen2);
                }
                Some(self.builtins.call(number, context))
            }
            _ => None,
        }
    }

    /// The model just precached as number `number`, `name`: a BSP is loaded for its hulls
    /// and bounds, a sprite for its bounds, and under Hexen II an alias model for its bounds
    /// (H2-10.5); under the others an alias model has the bounds `qc-builtins` gives (WORLD-8.2).
    pub(crate) fn loaded(&mut self, number: usize, name: &str, game: Game) {
        if name.ends_with(".bsp") {
            let Some(bytes) = (self.files)(name) else {
                return;
            };
            // H2-10.1: in the map's format.
            let format = self.collision.format();
            let Ok(bsp) = Bsp::read_format(&bytes, BspLoader::default(), format, &[]) else {
                return;
            };
            self.collision.add_brush(number, &bsp);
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
    /// the bounds `qc-builtins` gives.
    fn load_bounds(&mut self, name: &str, game: Game) {
        let formats = self.builtins.engine().profile.model_formats();
        let bounds = if name.ends_with(".spr") {
            (self.files)(name)
                .and_then(|bytes| {
                    SpriteFile::read(&bytes, formats)
                        .ok()
                        .map(|file| file.sprite.bounds())
                })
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
        self.builtins
            .engine_mut()
            .model_bounds
            .push((name.to_owned(), bounds));
    }

    /// Hexen II's builtins whose bytes are not Quake's (H2-13.16, H2-13.17), `None` for the
    /// others: `qc-builtins` runs each and counts its bytes. When the count grew, the bytes are
    /// written, as Quake's are (NET-5.1).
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
                | H2_DPRINTF
                | H2_DPRINTV
        ) {
            return None;
        }
        let before = self.builtins.engine().buffers;
        if let Err(error) = self.builtins.call(number, context) {
            return Some(Err(error));
        }
        let after = self.builtins.engine().buffers;
        let mut call = ServerCall::in_builtin(context, self);
        let unreliable = after.unreliable > before.unreliable;
        match number {
            SOUND if unreliable => call.hexen2_sound(&call.called_sound()),
            H2_STOPSOUND if unreliable => call.hexen2_channel_sound_call(ChannelSound::Stop),
            H2_UPDATESOUNDPOS if unreliable => {
                call.hexen2_channel_sound_call(ChannelSound::Position);
            }
            H2_PARTICLE2 if unreliable => call.hexen2_particles(Particles::Box),
            H2_PARTICLE3 if unreliable => call.hexen2_particles(Particles::Cube),
            H2_PARTICLE4 if unreliable => call.hexen2_particles(Particles::Ball),
            // These are always written: `qc-builtins` fails when the buffer is full.
            H2_RAIN_GO => call.hexen2_rain(),
            H2_PARTICLEEXPLOSION => call.hexen2_particle_explosion(),
            H2_WHITE_FLASH => call.hexen2_white_flash(),
            H2_ENDEFFECT if after.reliable > before.reliable => call.hexen2_end_effect(),
            AMBIENTSOUND if after.signon > before.signon => call.hexen2_ambientsound(),
            H2_LIGHTSTYLESTATIC => call.hexen2_lightstyle_static(),
            // A MSG_ONE write is not counted by `qc-builtins`: mirror it on success.
            H2_PLAQUE_DRAW => call.hexen2_plaque(),
            H2_STARTEFFECT => return Some(call.hexen2_start_effect()),
            H2_DPRINTF => {
                let number = math::ftos(call.vm.parm_float(PARM1));
                return Some(call.hexen2_dprint_value(&number));
            }
            H2_DPRINTV => {
                let vector = math::vtos(call.vm.parm_vector(PARM1));
                return Some(call.hexen2_dprint_value(&vector));
            }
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
        let mut call = ServerCall::in_builtin(context, self);
        match number {
            FINALE_FINISHED | CHECK_PLAYER_EX_FLAGS | WALK_PATH_TO_GOAL => call.set_return(0.0),
            LOCALSOUND => call.local_sound(),
            _ => Err(call.vm.run_error(ErrorKind::Builtin {
                message: "unimplemented builtin".to_owned(),
            })),
        }
    }

    /// `ED_Free`'s part outside the program, for the entity that parameter 0 names: when the builtin
    /// freed it, it leaves the map (WORLD-8.3) and has no alpha (NET-6.8).
    fn unlink_freed(&mut self, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        let entity = EdictNumber::new(Vm::Builtin(context).parm_edict(PARM0)?);
        if context.machine_view().edicts().is_free(entity) == Some(true) {
            self.unlink(entity);
        }
        Ok(())
    }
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
/// Hexen II's `dprintf` and `dprintv` (H2-4.15).
const H2_DPRINTF: u32 = 60;
const H2_DPRINTV: u32 = 64;
/// Hexen II's `tracearea` (H2-14.7).
const H2_TRACEAREA: u32 = 33;
/// Hexen II's `movestep` (H2-14.6).
const H2_MOVESTEP: u32 = 82;

impl Builtins for Server {
    fn limit(&self) -> Option<u32> {
        match self.table {
            BuiltinTable::Id => self.builtins.limit(),
            BuiltinTable::Rerelease => Some(RRE_NUM_BUILTINS),
        }
    }

    /// The engine's `rand()`, which `random` draws from too (H2-3.7).
    fn rand(&mut self) -> Option<u32> {
        self.builtins.rand()
    }

    fn engine_buffer(&mut self, value: i32) -> Option<&mut Vec<u8>> {
        self.builtins.engine_buffer(value)
    }

    /// `externs->Printf` (FTEVM-17.2): the warning is on the console and in `qconsole.log`.
    fn warn(&mut self, message: &str) {
        self.echo(message.as_bytes());
    }

    fn watched(&mut self, machine: &mut Machine, progs: &Progs<'_>, change: &WatchChange) {
        self.builtins.watched(machine, progs, change);
        let printed = core::mem::take(&mut self.builtins.engine_mut().console);
        self.echo(&printed);
    }

    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        let answered = match self.answer_fte(number, context) {
            Ok(Some(number)) => self.game_builtin(number, context),
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        let taken = ServerCall::in_builtin(context, self).take_map_words();
        let answered = answered.and(taken);
        let said = ServerCall::in_builtin(context, self).print_models();
        let answered = answered.and(said);
        let (machine, progs) = context.program();
        self.builtins.engine_mut().follow_settings(machine, progs);
        let printed = core::mem::take(&mut self.builtins.engine_mut().console);
        if !printed.is_empty() {
            let echoed = ServerCall::in_builtin(context, self).con_printf(&printed);
            return answered.and(echoed);
        }
        answered
    }

    fn run_ended(&mut self, machine: &Machine) {
        self.builtins.run_ended(machine);
    }

    fn engine_string(&self, value: i32) -> Option<&[u8]> {
        self.builtins.engine_string(value)
    }
}

impl FteHost for Server {
    fn base(&mut self) -> &mut BaseBuiltins {
        &mut self.builtins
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
        // NET-6.8: the next entity of the number has no alpha.
        self.messages.set_alpha(entity.index(), EntAlpha::DEFAULT);
    }

    fn world_builtin(
        &mut self,
        function: Function,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), RunError>> {
        let mut call = ServerCall::in_builtin(context, self);
        call.map_builtin(function)
            .or_else(|| call.command_builtin(function))
            .or_else(|| call.player_builtin(function))
            .or_else(|| call.slot_builtin(function))
            .or_else(|| call.info_builtin(function))
            .or_else(|| call.serving_builtin(function))
            .or_else(|| call.program_builtin(function))
            .or_else(|| call.animation_builtin(function))
            .or_else(|| call.fte_message(function))
    }

    fn reads_messages(&self, entity: EdictNumber) -> bool {
        let slot = ClientId::of_edict(entity.index()).and_then(|id| self.clients.get(id));
        slot.is_some_and(|slot| slot.is_active() && slot.kind == SlotKind::Local)
    }
}

/// The world's builtins (WORLD-8).
impl ServerCall<'_, '_, '_> {
    /// `setmodel`'s link (WORLD-8.1): Quake's links the edict, QuakeWorld's only when the model
    /// is inline, `*n` (QW-3.6).
    fn link_set_model(&mut self, ent: usize) -> Result<(), RunError> {
        let inline =
            self.string_text(self.entity_raw(ent, "model")).first() == Some(&INLINE_MODEL_PREFIX);
        match self.game() {
            Game::QuakeWorld if !inline => Ok(()),
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => self.link(ent),
        }
    }

    /// `PF_traceline` (WORLD-8.4, BUILTIN-14.1, BUILTIN-14.2), with Hexen II's `hull` 0
    /// (H2-14.1).
    fn traceline(&mut self) -> Result<(), RunError> {
        let v1 = Vec3::from(self.vm.parm_vector(PARM0));
        let v2 = Vec3::from(self.vm.parm_vector(PARM1));
        let kind = MoveKind::from_int(float_to_int(self.vm.parm_float(PARM2)), self.game());
        let pass = self.vm.parm_edict(PARM3)?;
        let trace =
            self.hull_cleared(pass, |call| call.trace((v1, POINT, POINT, v2), kind, pass))?;
        self.set_trace_globals(&trace);
        Ok(())
    }

    /// Hexen II's `PF_tracearea (v1, v2, mins, maxs, nomonsters, forent)` (H2-14.7): the box
    /// traced with `forent`'s `hull` 0 (H2-14.1), into the trace globals.
    fn hexen2_tracearea(&mut self) -> Result<(), RunError> {
        let [v1, v2, mins, maxs] =
            [PARM0, PARM1, PARM2, PARM3].map(|parm| Vec3::from(self.vm.parm_vector(parm)));
        let kind = MoveKind::from_int(float_to_int(self.vm.parm_float(PARM4)), Game::Hexen2);
        let ent = self.vm.parm_edict(PARM5)?;
        let trace = self.hull_cleared(ent, |call| call.trace((v1, mins, maxs, v2), kind, ent))?;
        self.set_trace_globals(&trace);
        Ok(())
    }

    /// `PF_checkclient` (WORLD-8.7, BUILTIN-14.3): the client `self` might see, or the world.
    fn checkclient(&mut self) -> Result<(), RunError> {
        let clock = self.clock();
        let state = self.server.builtins.engine().checkclient;
        if clock - state.last_check_time >= BUILTIN_CHECKCLIENT_INTERVAL {
            let chosen = self.new_check_client(state.last_check);
            let check = &mut self.server.builtins.engine_mut().checkclient;
            check.last_check = chosen;
            check.last_check_time = clock;
        }
        let chosen =
            usize::try_from(self.server.builtins.engine().checkclient.last_check).unwrap_or(0);
        if self.is_free(chosen) || self.float(chosen, "health") <= 0.0 {
            return self.set_return_entity(0);
        }
        // "if current entity can't possibly see the check entity, return 0"
        let view = self.eye(self.self_edict());
        let watched = &self.server.watched;
        // FTEBI-33.1: FTE's sees only so far.
        let visible = watched.sees(&self.server.messages.vis, view)
            && (!self.is_ftes() || watched.is_near(view));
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
        let ent = self.vm.parm_edict(PARM0)?;
        let is_fte = self.is_ftes();
        // FTE has one `aim` for every game.
        let hexen2 = match self.game() {
            Game::Hexen2 => !is_fte,
            Game::Quake | Game::QuakeWorld => false,
        };
        // H2-14.8: Hexen II shoots from its second argument.
        let shot = if hexen2 {
            Vec3::from(self.vm.parm_vector(PARM1))
        } else {
            self.vector(ent, "origin")
        };
        let mut start = shot;
        start[Axis::Z] += if is_fte {
            self.vector(ent, "view_ofs").z()
        } else {
            AIM_EYE
        };
        let forward = self.global_vector("v_forward");
        if is_fte && self.allowed_aim(ent) >= 1.0 {
            return self.set_return_vector(forward);
        }
        // QW-3.9: QuakeWorld's "noaim option", a client below slot 32 whose userinfo's `noaim`
        // is above 0, `if (i>0 && i<MAX_CLIENTS)`, aims straight ahead.
        if match self.game() {
            Game::QuakeWorld => !is_fte && ent < QW_LIMIT_MAX_CLIENTS,
            Game::Quake | Game::Hexen2 => false,
        } && let Some(slot) = ent.checked_sub(1)
        {
            let engine = self.server.builtins.engine_mut();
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
        if let Some(hit) = self.aimed_at(ent, line)?
            && self.float(hit, "takedamage") == aimed
            && (!teamplay || team <= 0.0 || team != self.float(hit, "team"))
        {
            return self.set_return_vector(forward);
        }
        // "try all possible entities"
        let mut bestdist = self.setting(Setting::Aim);
        let mut bestent = None;
        let edicts = self.vm.machine_view().edicts().num_edicts();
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
            if self.aimed_at(ent, line)? == Some(check) {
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

    /// What a shot of `ent`'s along `line` hits.
    fn aimed_at(
        &mut self,
        ent: usize,
        line: (Vec3, Vec3, Vec3, Vec3),
    ) -> Result<Option<usize>, RunError> {
        if self.is_ftes() {
            return Ok(self.world_move(line, MoveFlags::NORMAL, ent)?.trace.ent);
        }
        let trace = self.hull_cleared(ent, |call| call.trace(line, MoveKind::Normal, ent))?;
        Ok(trace.ent)
    }

    /// `PF_newcheckclient` (WORLD-8.7): from after `check`, the next client edict that is not
    /// free, has health above 0 and no `FL_NOTARGET`, or `check` itself when none other does;
    /// its PVS is stored.
    fn new_check_client(&mut self, check: i32) -> i32 {
        // QW-3.9: QuakeWorld's cycle is over all of its client slots, `MAX_CLIENTS`.
        let maxclients = i32::try_from(self.vm.machine_view().edicts().client_slots()).unwrap_or(1);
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
        let vis = &self.server.messages.vis;
        let leaves = vis.point_in_leaf(org).and_then(|leaf| vis.leaf_row(leaf));
        // FTEBI-33.1: with `sv_nopvs` the map is not asked.
        let is_asked = !self.is_ftes() || !self.is_on("sv_nopvs");
        self.server.watched = Watched::new(org, is_asked.then(|| leaves.unwrap_or_default()));
        i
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
        self.link(ent)?;
        let flags = self.flags(ent) | FL_ONGROUND;
        self.set_flags(ent, flags);
        self.set_entity(ent, "groundentity", trace.ent.unwrap_or(0));
        self.set_return(1.0)
    }
}
