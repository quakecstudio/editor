// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_QCStatEval, SV_QCStatGlobal, SV_QCStatPtr, SV_QCStatName, SV_QCStatFieldIdx, SV_UpdateQCStats, SV_CalcClientStats, SV_UpdateClientStats
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_clientstat, PF_globalstat, PF_pointerstat, PR_LoadGlabalStruct, PF_h2updateinfoplaque

//! The numbers and texts about its player that a client is told of (FTENET-5).

use std::collections::BTreeMap;

use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{ErrorKind, InProgram, RunError};

use super::snapshot::Viewing;
use crate::builtins::{PARM0, PARM1, PARM2};
use crate::clients::{ClientId, ClientSlot};
use crate::protocol::SVC_UPDATESTAT;
use crate::protocol::fteqw::{SVC_STAT_FLOAT, SVC_STAT_TEXT};
use crate::protocol::quakeworld::SVC_UPDATESTATLONG;
use crate::server::ServerCall;
use crate::settings::Setting;

/// `MAX_CL_STATS`.
pub(super) const MAX_STATS: usize = 256;

/// `STAT_*`: what each number is about.
mod stat {
    pub(super) const HEALTH: usize = 0;
    pub(super) const WEAPON_MODEL: usize = 2;
    pub(super) const AMMO: usize = 3;
    pub(super) const ARMOR: usize = 4;
    pub(super) const WEAPON_FRAME: usize = 5;
    pub(super) const SHELLS: usize = 6;
    pub(super) const NAILS: usize = 7;
    pub(super) const ROCKETS: usize = 8;
    pub(super) const CELLS: usize = 9;
    pub(super) const ACTIVE_WEAPON: usize = 10;
    pub(super) const ITEMS: usize = 15;
    pub(super) const VIEW_HEIGHT: usize = 16;
    pub(super) const VIEW2: usize = 20;
    pub(super) const VIEW_ZOOM: usize = 21;
    pub(super) const IDEAL_PITCH: usize = 25;
    pub(super) const PUNCH_ANGLE: usize = 26;
    pub(super) const MOVE_FLAGS: usize = 225;
    pub(super) const FRICTION: usize = 238;
    pub(super) const WATER_FRICTION: usize = 239;
    pub(super) const TIC_RATE: usize = 240;
    pub(super) const TIME_SCALE: usize = 241;
    pub(super) const GRAVITY: usize = 242;
    pub(super) const STOP_SPEED: usize = 243;
    pub(super) const MAX_SPEED: usize = 244;
    pub(super) const SPECTATOR_MAX_SPEED: usize = 245;
    pub(super) const ACCELERATE: usize = 246;
    pub(super) const AIR_ACCELERATE: usize = 247;
    pub(super) const WATER_ACCELERATE: usize = 248;
    pub(super) const OWN_GRAVITY: usize = 249;
    pub(super) const JUMP_VELOCITY: usize = 250;
    pub(super) const EDGE_FRICTION: usize = 251;
    pub(super) const MAX_AIR_SPEED: usize = 252;
    pub(super) const STEP_HEIGHT: usize = 253;
    pub(super) const AIR_ACCELERATE_QW: usize = 254;
    /// The two parts of Hexen II's objectives.
    pub(super) const OBJECTIVES: [i32; 2] = [83, 84];
}

/// `STAT_VIEWZOOM_SCALE`.
const ZOOM_SCALE: f32 = 255.0;
/// `items2` above the items, and the runes above all.
const ITEMS2_AT: u32 = 23;
const RUNES_AT: u32 = 28;
/// `MOVEFLAG_VALID | MOVEFLAG_QWCOMPAT`.
const QUAKEWORLD_MOVES: u32 = 0x8000_0000 | 0x0001_0000 | 1 << 1;
/// What `sv_mintic` is when it is 0, the upward speed of a jump, and the most that a player gains in
/// the air.
const TICS: f32 = 72.0;
const JUMP: f32 = 270.0;
const AIR_SPEED: f32 = 30.0;
/// `sv_airaccelerate` and `pm_edgefriction`, where they are not set.
const AIR_ACCELERATION: f32 = 0.7;

/// The fields of a Hexen II player that its client is told of, from the first one's number on.
const HEXEN2_FIRST: i32 = 32;
const HEXEN2: [&str; 50] = [
    "level",
    "intelligence",
    "wisdom",
    "strength",
    "dexterity",
    "bluemana",
    "greenmana",
    "experience",
    "cnt_torch",
    "cnt_h_boost",
    "cnt_sh_boost",
    "cnt_mana_boost",
    "cnt_teleport",
    "cnt_tome",
    "cnt_summon",
    "cnt_invisibility",
    "cnt_glyph",
    "cnt_haste",
    "cnt_blast",
    "cnt_polymorph",
    "cnt_flight",
    "cnt_cubeofforce",
    "cnt_invincibility",
    "artifact_active",
    "artifact_low",
    "movetype",
    "cameramode",
    "hasted",
    "inventory",
    "rings_active",
    "rings_low",
    "armor_helmet",
    "armor_amulet",
    "armor_breastplate",
    "armor_bracer",
    "ring_flight",
    "ring_water",
    "ring_turning",
    "ring_regeneration",
    "puzzle_inv1",
    "puzzle_inv2",
    "puzzle_inv3",
    "puzzle_inv4",
    "puzzle_inv5",
    "puzzle_inv6",
    "puzzle_inv7",
    "puzzle_inv8",
    "max_health",
    "max_mana",
    "flags",
];

/// What a number is read as, `ev_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Float,
    Vector,
    Entity,
    Whole,
    Wide,
    Double,
    /// Nothing is read as it is.
    Other,
}

impl Kind {
    fn of(number: i32) -> Self {
        match number {
            1 => Self::Text,
            2 => Self::Float,
            3 => Self::Vector,
            4 => Self::Entity,
            8 | 9 => Self::Whole,
            10 | 11 => Self::Wide,
            12 => Self::Double,
            _ => Self::Other,
        }
    }
}

/// Where a number of the program's is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// A field of the player, by its slot.
    Field(usize),
    Global(i32),
    /// An address in the program's memory.
    Memory(u32),
    /// One of the two parts of Hexen II's objectives.
    Objectives(usize),
}

/// `qcstat_t`: a number that the program has its clients told of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProgramStat {
    number: i32,
    kind: Kind,
    place: Place,
}

/// `qcstats`: all of them.
#[derive(Clone, Debug, Default)]
pub(super) struct ProgramStats {
    stats: Vec<ProgramStat>,
}

/// The numbers and the texts of a client, by their numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ToldStats {
    /// Each number is a float, or a whole one when the float is 0.
    numbers: BTreeMap<u8, (f32, i32)>,
    texts: BTreeMap<u8, Vec<u8>>,
}

impl ToldStats {
    fn whole(&mut self, number: usize, value: i32) {
        if let Ok(number) = u8::try_from(number) {
            self.numbers.entry(number).or_default().1 = value;
        }
    }

    fn float(&mut self, number: usize, value: f32) {
        if let Ok(number) = u8::try_from(number) {
            self.numbers.entry(number).or_default().0 = value;
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// `SV_QCStatEval`: client programs are told of what is at `place` as number `number`
    /// (FTENET-5.4).
    fn add_stat(&mut self, stat: ProgramStat) -> Result<(), RunError> {
        let stats = &mut self.server.fte.stats.stats;
        if stats.len() == MAX_STATS {
            return self.con_printf(b"Too many stat types\n");
        }
        // Texts have numbers of their own.
        let is_text = stat.kind == Kind::Text;
        let same = stats
            .iter_mut()
            .find(|other| other.number == stat.number && (other.kind == Kind::Text) == is_text);
        match same {
            Some(same) => *same = stat,
            None => stats.push(stat),
        }
        Ok(())
    }

    /// The end of `PR_LoadGlabalStruct`: what a Hexen II client is told of (FTENET-5.5).
    pub(crate) fn add_hexen2_stats(&mut self) -> Result<(), RunError> {
        for (number, name) in (HEXEN2_FIRST..).zip(HEXEN2) {
            let machine = self.vm.machine_view();
            let field = machine.find_field(self.vm.progs(), name.as_bytes());
            let Some(field) = field.and_then(|def| usize::try_from(def.ofs).ok()) else {
                continue;
            };
            let kind = match name {
                "cameramode" => Kind::Entity,
                name if name.starts_with("puzzle_inv") => Kind::Text,
                _ => Kind::Float,
            };
            self.add_stat(ProgramStat {
                number,
                kind,
                place: Place::Field(field),
            })?;
        }
        for (part, number) in stat::OBJECTIVES.into_iter().enumerate() {
            self.add_stat(ProgramStat {
                number,
                kind: Kind::Whole,
                place: Place::Objectives(part),
            })?;
        }
        Ok(())
    }

    /// The first slots of what a program's number is made of.
    fn slots_at(&self, place: Place, n: usize) -> [Slot; 3] {
        let machine = self.vm.machine_view();
        let part = |part: usize| match place {
            Place::Field(field) => machine
                .edicts()
                .field(EdictNumber::new(n), field.saturating_add(part)),
            Place::Global(first) => {
                let at = first.saturating_add(i32::try_from(part).unwrap_or(0));
                machine.global(at).ok()
            }
            Place::Memory(address) => {
                let skipped = u32::try_from(part.saturating_mul(size_of::<Slot>())).ok()?;
                let address = address.checked_add(skipped)?;
                let bytes = machine.read_memory(address, size_of::<Slot>())?;
                Some(Slot::from_bits(u32::from_le_bytes(bytes.try_into().ok()?)))
            }
            Place::Objectives(which) => {
                let masks = self.server.builtins.engine().objectives.masks();
                masks.get(which).copied().map(Slot::from_bits)
            }
        };
        [0, 1, 2].map(|n| part(n).unwrap_or(Slot::ZERO))
    }

    /// `SV_UpdateQCStats`: the program's own numbers, of player `n`.
    fn read_stats(&self, n: usize, told: &mut ToldStats) {
        for ProgramStat {
            number,
            kind,
            place,
        } in &self.server.fte.stats.stats
        {
            // FTENET-5.4: a number that no client keeps is not sent.
            let Ok(number) = usize::try_from(*number) else {
                continue;
            };
            let [first, second, third] = self.slots_at(*place, n);
            let wide = u64::from(first.bits()) | u64::from(second.bits()) << u32::BITS;
            match kind {
                Kind::Float => told.float(number, first.as_f32()),
                Kind::Double => told.float(number, double_to_float(f64::from_bits(wide))),
                Kind::Vector => {
                    for (at, part) in (number..).zip([first, second, third]) {
                        told.float(at, part.as_f32());
                    }
                }
                Kind::Whole => told.whole(number, first.as_i32()),
                Kind::Wide => {
                    for (at, part) in (number..).zip([first, second]) {
                        told.whole(at, part.as_i32());
                    }
                }
                Kind::Entity => {
                    let entity = self.edict_of(first.as_i32());
                    told.whole(number, i32::try_from(entity).unwrap_or(0));
                }
                Kind::Text => {
                    if let Ok(number) = u8::try_from(number) {
                        let text = self.string_text(first.as_i32());
                        told.texts.insert(number, text);
                    }
                }
                Kind::Other => {}
            }
        }
    }

    /// `SV_CalcClientStats`: what client `id` is to know now (FTENET-5.2, FTENET-5.3).
    fn stats_of(&mut self, id: ClientId) -> Result<ToldStats, RunError> {
        let slot = self.server.clients.get(id);
        let followed = slot.and_then(ClientSlot::followed);
        let n = followed.unwrap_or(id).edict();
        let weapon = self.string_text(self.entity_raw(n, "weaponmodel"));
        let weapon = self.model_index(&weapon)?;
        let mut stats = ToldStats::default();
        for (number, name) in [
            (stat::HEALTH, "health"),
            (stat::AMMO, "currentammo"),
            (stat::ARMOR, "armorvalue"),
            (stat::WEAPON_FRAME, "weaponframe"),
            (stat::SHELLS, "ammo_shells"),
            (stat::NAILS, "ammo_nails"),
            (stat::ROCKETS, "ammo_rockets"),
            (stat::CELLS, "ammo_cells"),
            (stat::ACTIVE_WEAPON, "weapon"),
        ] {
            stats.float(number, self.float(n, name));
        }
        stats.whole(stat::WEAPON_MODEL, weapon);
        let more = match self.progs_field(n, "items2") {
            Some(items2) => float_to_int(items2.as_f32()).wrapping_shl(ITEMS2_AT),
            None => {
                let runes = self.global("serverflags").as_f32();
                float_to_int(runes).wrapping_shl(RUNES_AT)
            }
        };
        stats.whole(stat::ITEMS, float_to_int(self.float(n, "items")) | more);
        stats.float(stat::VIEW_HEIGHT, self.vector(n, "view_ofs").z());
        stats.float(stat::IDEAL_PITCH, self.progs_float(n, "idealpitch"));
        let punch = self.progs_vector(n, "punchangle").get();
        for (number, angle) in (stat::PUNCH_ANGLE..).zip(punch) {
            stats.float(number, angle);
        }
        let second = self.edict_of(self.progs_raw(n, "view2"));
        stats.whole(stat::VIEW2, i32::try_from(second).unwrap_or(0));
        let zoom = match self.progs_float(n, "viewzoom") {
            0.0 => ZOOM_SCALE,
            zoom => (zoom * ZOOM_SCALE).max(1.0),
        };
        stats.float(stat::VIEW_ZOOM, zoom);
        self.add_moves(id, &mut stats);
        self.read_stats(n, &mut stats);
        Ok(stats)
    }

    /// The rules that the client is to predict its moves by.
    fn add_moves(&self, id: ClientId, stats: &mut ToldStats) {
        let n = id.edict();
        let gravity = self.setting(Setting::Gravity);
        let own = match (self.progs_float(n, "gravity"), self.game()) {
            (0.0, Game::Quake | Game::Hexen2) => 1.0,
            (own, _) => own * gravity / gravity,
        };
        let tic = match self.number_when_set("sv_mintic").unwrap_or(0.0) {
            0.0 => 1.0 / TICS,
            tic => tic,
        };
        stats.whole(stat::MOVE_FLAGS, QUAKEWORLD_MOVES.cast_signed());
        for (number, value) in [
            (stat::FRICTION, self.setting(Setting::Friction)),
            (stat::WATER_FRICTION, self.setting(Setting::WaterFriction)),
            (stat::TIC_RATE, tic),
            (
                stat::TIME_SCALE,
                self.number_when_set("sv_gamespeed").unwrap_or(1.0),
            ),
            (stat::GRAVITY, gravity),
            (stat::STOP_SPEED, self.setting(Setting::StopSpeed)),
            (stat::MAX_SPEED, self.top_speed(n)),
            (
                stat::SPECTATOR_MAX_SPEED,
                self.setting(Setting::SpectatorMaxSpeed),
            ),
            (stat::ACCELERATE, self.setting(Setting::Accelerate)),
            (
                stat::AIR_ACCELERATE,
                self.number_when_set("sv_airaccelerate")
                    .unwrap_or(AIR_ACCELERATION),
            ),
            (
                stat::WATER_ACCELERATE,
                self.setting(Setting::WaterAccelerate),
            ),
            (stat::OWN_GRAVITY, own),
            (stat::JUMP_VELOCITY, JUMP),
            // An empty one is 0, as `cvar_t.value` has it.
            (
                stat::EDGE_FRICTION,
                self.number_when_set("pm_edgefriction").unwrap_or(0.0),
            ),
            (stat::MAX_AIR_SPEED, AIR_SPEED),
            (stat::STEP_HEIGHT, self.step_height()),
            (stat::AIR_ACCELERATE_QW, 1.0),
        ] {
            stats.float(number, value);
        }
    }

    /// `client->maxspeed`, of player `n`.
    fn top_speed(&self, n: usize) -> f32 {
        let speed = match (self.progs_float(n, "maxspeed"), self.game()) {
            (0.0, Game::Quake | Game::Hexen2) => self.setting(Setting::MaxSpeed),
            (own, _) => own,
        };
        self.hasted(n, speed)
    }

    /// `SV_UpdateClientStats`: tells client `id` of what has changed (FTENET-5.1).
    pub(crate) fn stats_message(&mut self, id: ClientId) -> Result<Vec<u8>, RunError> {
        let now = self.stats_of(id)?;
        let is_whole = self.is_on("dpcompat_stats");
        let whole_stat = match self.game() {
            Game::Quake | Game::Hexen2 => SVC_UPDATESTAT,
            Game::QuakeWorld => SVC_UPDATESTATLONG.into(),
        };
        let Viewing { stats: before, .. } = self.viewing(id);
        let before = core::mem::take(before);
        let bytes = self.message_of(|message| {
            for (number, (float, whole)) in &now.numbers {
                let old = before.numbers.get(number).copied().unwrap_or_default();
                if (old.0.to_bits(), old.1) == (float.to_bits(), *whole) {
                    continue;
                }
                let cut = float_to_int(*float);
                #[expect(
                    clippy::float_cmp,
                    reason = "spec FTENET-5.1: `fval != (float)(int)fval`"
                )]
                let is_part = int_to_float(cut) != *float;
                if is_part && !is_whole {
                    message.write_byte(SVC_STAT_FLOAT.into());
                    message.write_byte((*number).into());
                    message.write_float(*float);
                } else {
                    message.write_byte(whole_stat);
                    message.write_byte((*number).into());
                    message.write_long(if *float == 0.0 { *whole } else { cut });
                }
            }
            for (number, text) in &now.texts {
                if before.texts.get(number).map_or_default(Vec::as_slice) != text {
                    message.write_byte(SVC_STAT_TEXT.into());
                    message.write_byte((*number).into());
                    message.write_string(text);
                }
            }
        });
        self.viewing(id).stats = now;
        Ok(bytes)
    }

    /// The number and the kind that a program passes for something of its own. FTE has no kind
    /// under 0.
    fn stat_named(&mut self) -> Result<Option<(i32, Kind)>, RunError> {
        let number = float_to_int(self.vm.parm_float(PARM0));
        let kind = float_to_int(self.vm.parm_float(PARM1));
        Ok((kind >= 0).then(|| (number, Kind::of(kind))))
    }

    /// `clientstat`.
    pub(super) fn clientstat(&mut self) -> Result<(), RunError> {
        let Some((number, kind)) = self.stat_named()? else {
            return Ok(());
        };
        let field = self.vm.parm_raw(PARM2);
        let machine = self.vm.machine_view();
        let known = machine.field_name(self.vm.progs(), field).is_some();
        let Some(field) = usize::try_from(field).ok().filter(|_| known) else {
            return self.con_printf(b"invalid field for csqc stat\n");
        };
        self.add_stat(ProgramStat {
            number,
            kind,
            place: Place::Field(field),
        })
    }

    /// `globalstat`.
    pub(super) fn globalstat(&mut self) -> Result<(), RunError> {
        let name = self.parm_texts(PARM2)?;
        let Some((number, kind)) = self.stat_named()? else {
            return Ok(());
        };
        let machine = self.vm.machine_view();
        let global = machine.find_global(self.vm.progs(), &name, InProgram::First);
        let Some(global) = global.and_then(|def| i32::try_from(def.ofs).ok()) else {
            let text = [
                b"couldn't find named global for csqc stat (".as_slice(),
                &name,
                b")\n",
            ];
            return self.con_printf(&text.concat());
        };
        self.add_stat(ProgramStat {
            number,
            kind,
            place: Place::Global(global),
        })
    }

    /// `pointerstat`.
    pub(super) fn pointerstat(&mut self) -> Result<(), RunError> {
        let number = float_to_int(self.vm.parm_float(PARM0));
        let kind = Kind::of(float_to_int(self.vm.parm_float(PARM1)));
        let pointer = self.vm.parm_raw(PARM2);
        let slots = match kind {
            Kind::Vector => PROGS_VECTOR_SLOTS,
            _ => 1_usize,
        };
        let size = slots.saturating_mul(size_of::<Slot>());
        let machine = self.vm.machine_view();
        // FTENET-5.4: memory that is not there ends the program.
        let address = u32::try_from(pointer)
            .ok()
            .filter(|address| machine.read_memory(*address, size).is_some());
        let Some(address) = address else {
            let message = match pointer {
                0 => "QCVM address 0 is not valid.\n".into(),
                pointer => format!("QCVM address {pointer:#x} is not valid.\n"),
            };
            return Err(self.vm.run_error(ErrorKind::Builtin { message }));
        };
        self.add_stat(ProgramStat {
            number,
            kind,
            place: Place::Memory(address),
        })
    }
}
