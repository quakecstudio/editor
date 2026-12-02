// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/progdefs.q1, globalvars_t, entvars_t
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/progdefs.h, globalvars_t, entvars_t

//! The system globals and fields the engine and QuakeC share at fixed slots.
//!
//! The engine reads and writes these as members of a C struct laid over the globals and over
//! each edict's fields, so each one is at a fixed slot and is never looked up by name
//! (EDICT-2, EDICT-3). This module names them with their slots and types, and offers lookup
//! by slot and by name over the fixed tables, for tools and the simulation; the engine's own
//! access is by slot (EDICT-2.3, EDICT-3.2).

use qc_progs::Game;
use qc_types::Etype;
use std::fmt::Write as _;

/// One system global or field: its name, its first slot and its type.
///
/// For a vector the slot is the x component; the y and z follow (EDICT-2.1, EDICT-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SysVar {
    /// The name id's `progdefs.q1` declares, as QuakeC source writes it.
    pub name: &'static str,
    /// The slot the value starts at.
    pub slot: usize,
    /// The value's type.
    pub etype: Etype,
}

/// Declares a table of system variables and an enum with one variant each, from one list, so
/// the two cannot disagree: `$table` is the `[SysVar]` in slot order, `$enum` names each entry,
/// and `$enum::var` is its row.
macro_rules! system_vars {
    (
        $(#[$table_meta:meta])*
        $table:ident;
        $(#[$enum_meta:meta])*
        $enum:ident;
        $($variant:ident = ($name:literal, $slot:literal, $etype:ident),)*
    ) => {
        $(#[$table_meta])*
        pub const $table: &[SysVar] = &[$(SysVar {
            name: $name,
            slot: $slot,
            etype: Etype::$etype,
        }),*];

        $(#[$enum_meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $enum {
            $(
                #[doc = concat!("`", $name, "`, slot ", stringify!($slot), ".")]
                $variant,
            )*
        }

        impl $enum {
            /// Every one, in slot order.
            pub const ALL: &[Self] = &[$(Self::$variant),*];

            /// Its row of the table: name, first slot and type.
            #[must_use]
            pub const fn var(self) -> SysVar {
                match self {
                    $(Self::$variant => SysVar {
                        name: $name,
                        slot: $slot,
                        etype: Etype::$etype,
                    },)*
                }
            }

            /// The slot its value starts at.
            #[must_use]
            pub const fn slot(self) -> usize {
                self.var().slot
            }

            /// The slot its value starts at, as the VM addresses globals and fields.
            #[must_use]
            pub const fn ofs(self) -> i32 {
                match self {
                    $(Self::$variant => $slot,)*
                }
            }

            /// Its name, as QuakeC source writes it.
            #[must_use]
            pub const fn name(self) -> &'static str {
                self.var().name
            }
        }
    };
}

system_vars! {
    /// The 64 system globals, slots 28 to 91, in slot order.
    ///
    /// Implements EDICT-2.1, from `globalvars_t` in `WinQuake/progdefs.q1`: the 64 slots from
    /// `PROGS_RESERVED_OFS` (28) up to but not including `end_sys_globals` (92). `end_sys_globals`
    /// is not itself a system global (EDICT-2.2).
    SYSTEM_GLOBALS;
    /// One system global, by its name in `progdefs.q1`; its row of [`SYSTEM_GLOBALS`] is [`SysGlobal::var`].
    SysGlobal;
    SelfEntity = ("self", 28, Entity),
    Other = ("other", 29, Entity),
    World = ("world", 30, Entity),
    Time = ("time", 31, Float),
    Frametime = ("frametime", 32, Float),
    ForceRetouch = ("force_retouch", 33, Float),
    Mapname = ("mapname", 34, String),
    Deathmatch = ("deathmatch", 35, Float),
    Coop = ("coop", 36, Float),
    Teamplay = ("teamplay", 37, Float),
    Serverflags = ("serverflags", 38, Float),
    TotalSecrets = ("total_secrets", 39, Float),
    TotalMonsters = ("total_monsters", 40, Float),
    FoundSecrets = ("found_secrets", 41, Float),
    KilledMonsters = ("killed_monsters", 42, Float),
    Parm1 = ("parm1", 43, Float),
    Parm2 = ("parm2", 44, Float),
    Parm3 = ("parm3", 45, Float),
    Parm4 = ("parm4", 46, Float),
    Parm5 = ("parm5", 47, Float),
    Parm6 = ("parm6", 48, Float),
    Parm7 = ("parm7", 49, Float),
    Parm8 = ("parm8", 50, Float),
    Parm9 = ("parm9", 51, Float),
    Parm10 = ("parm10", 52, Float),
    Parm11 = ("parm11", 53, Float),
    Parm12 = ("parm12", 54, Float),
    Parm13 = ("parm13", 55, Float),
    Parm14 = ("parm14", 56, Float),
    Parm15 = ("parm15", 57, Float),
    Parm16 = ("parm16", 58, Float),
    VForward = ("v_forward", 59, Vector),
    VUp = ("v_up", 62, Vector),
    VRight = ("v_right", 65, Vector),
    TraceAllsolid = ("trace_allsolid", 68, Float),
    TraceStartsolid = ("trace_startsolid", 69, Float),
    TraceFraction = ("trace_fraction", 70, Float),
    TraceEndpos = ("trace_endpos", 71, Vector),
    TracePlaneNormal = ("trace_plane_normal", 74, Vector),
    TracePlaneDist = ("trace_plane_dist", 77, Float),
    TraceEnt = ("trace_ent", 78, Entity),
    TraceInopen = ("trace_inopen", 79, Float),
    TraceInwater = ("trace_inwater", 80, Float),
    MsgEntity = ("msg_entity", 81, Entity),
    Main = ("main", 82, Function),
    Startframe = ("StartFrame", 83, Function),
    Playerprethink = ("PlayerPreThink", 84, Function),
    Playerpostthink = ("PlayerPostThink", 85, Function),
    Clientkill = ("ClientKill", 86, Function),
    Clientconnect = ("ClientConnect", 87, Function),
    Putclientinserver = ("PutClientInServer", 88, Function),
    Clientdisconnect = ("ClientDisconnect", 89, Function),
    Setnewparms = ("SetNewParms", 90, Function),
    Setchangeparms = ("SetChangeParms", 91, Function),
}

system_vars! {
    /// The 105 system fields, slots 0 to 104, in slot order.
    ///
    /// Implements EDICT-3.1, from `entvars_t` in `WinQuake/progdefs.q1`: every field slot up to
    /// but not including `end_sys_fields` (105). A mod's own fields follow from slot 105
    /// (EDICT-3.2).
    SYSTEM_FIELDS;
    /// One system field, by its name in `progdefs.q1`; its row of [`SYSTEM_FIELDS`] is [`SysField::var`].
    SysField;
    Modelindex = ("modelindex", 0, Float),
    Absmin = ("absmin", 1, Vector),
    Absmax = ("absmax", 4, Vector),
    Ltime = ("ltime", 7, Float),
    Movetype = ("movetype", 8, Float),
    Solid = ("solid", 9, Float),
    Origin = ("origin", 10, Vector),
    Oldorigin = ("oldorigin", 13, Vector),
    Velocity = ("velocity", 16, Vector),
    Angles = ("angles", 19, Vector),
    Avelocity = ("avelocity", 22, Vector),
    Punchangle = ("punchangle", 25, Vector),
    Classname = ("classname", 28, String),
    Model = ("model", 29, String),
    Frame = ("frame", 30, Float),
    Skin = ("skin", 31, Float),
    Effects = ("effects", 32, Float),
    Mins = ("mins", 33, Vector),
    Maxs = ("maxs", 36, Vector),
    Size = ("size", 39, Vector),
    Touch = ("touch", 42, Function),
    Use = ("use", 43, Function),
    Think = ("think", 44, Function),
    Blocked = ("blocked", 45, Function),
    Nextthink = ("nextthink", 46, Float),
    Groundentity = ("groundentity", 47, Entity),
    Health = ("health", 48, Float),
    Frags = ("frags", 49, Float),
    Weapon = ("weapon", 50, Float),
    Weaponmodel = ("weaponmodel", 51, String),
    Weaponframe = ("weaponframe", 52, Float),
    Currentammo = ("currentammo", 53, Float),
    AmmoShells = ("ammo_shells", 54, Float),
    AmmoNails = ("ammo_nails", 55, Float),
    AmmoRockets = ("ammo_rockets", 56, Float),
    AmmoCells = ("ammo_cells", 57, Float),
    Items = ("items", 58, Float),
    Takedamage = ("takedamage", 59, Float),
    Chain = ("chain", 60, Entity),
    Deadflag = ("deadflag", 61, Float),
    ViewOfs = ("view_ofs", 62, Vector),
    Button0 = ("button0", 65, Float),
    Button1 = ("button1", 66, Float),
    Button2 = ("button2", 67, Float),
    Impulse = ("impulse", 68, Float),
    Fixangle = ("fixangle", 69, Float),
    VAngle = ("v_angle", 70, Vector),
    Idealpitch = ("idealpitch", 73, Float),
    Netname = ("netname", 74, String),
    Enemy = ("enemy", 75, Entity),
    Flags = ("flags", 76, Float),
    Colormap = ("colormap", 77, Float),
    Team = ("team", 78, Float),
    MaxHealth = ("max_health", 79, Float),
    TeleportTime = ("teleport_time", 80, Float),
    Armortype = ("armortype", 81, Float),
    Armorvalue = ("armorvalue", 82, Float),
    Waterlevel = ("waterlevel", 83, Float),
    Watertype = ("watertype", 84, Float),
    IdealYaw = ("ideal_yaw", 85, Float),
    YawSpeed = ("yaw_speed", 86, Float),
    Aiment = ("aiment", 87, Entity),
    Goalentity = ("goalentity", 88, Entity),
    Spawnflags = ("spawnflags", 89, Float),
    Target = ("target", 90, String),
    Targetname = ("targetname", 91, String),
    DmgTake = ("dmg_take", 92, Float),
    DmgSave = ("dmg_save", 93, Float),
    DmgInflictor = ("dmg_inflictor", 94, Entity),
    Owner = ("owner", 95, Entity),
    Movedir = ("movedir", 96, Vector),
    Message = ("message", 99, String),
    Sounds = ("sounds", 100, Float),
    Noise = ("noise", 101, String),
    Noise1 = ("noise1", 102, String),
    Noise2 = ("noise2", 103, String),
    Noise3 = ("noise3", 104, String),
}

system_vars! {
    /// QuakeWorld's 62 system globals, slots 28 to 89, in slot order.
    ///
    /// Implements QW-1.3, from `globalvars_t` in `QW/server/progdefs.h`: Quake's less
    /// `deathmatch`, `coop` and `teamplay`, with `newmis` after `frametime`.
    QW_SYSTEM_GLOBALS;
    /// One QuakeWorld system global; its row of [`QW_SYSTEM_GLOBALS`] is [`QwSysGlobal::var`].
    QwSysGlobal;
    SelfEntity = ("self", 28, Entity),
    Other = ("other", 29, Entity),
    World = ("world", 30, Entity),
    Time = ("time", 31, Float),
    Frametime = ("frametime", 32, Float),
    Newmis = ("newmis", 33, Entity),
    ForceRetouch = ("force_retouch", 34, Float),
    Mapname = ("mapname", 35, String),
    Serverflags = ("serverflags", 36, Float),
    TotalSecrets = ("total_secrets", 37, Float),
    TotalMonsters = ("total_monsters", 38, Float),
    FoundSecrets = ("found_secrets", 39, Float),
    KilledMonsters = ("killed_monsters", 40, Float),
    Parm1 = ("parm1", 41, Float),
    Parm2 = ("parm2", 42, Float),
    Parm3 = ("parm3", 43, Float),
    Parm4 = ("parm4", 44, Float),
    Parm5 = ("parm5", 45, Float),
    Parm6 = ("parm6", 46, Float),
    Parm7 = ("parm7", 47, Float),
    Parm8 = ("parm8", 48, Float),
    Parm9 = ("parm9", 49, Float),
    Parm10 = ("parm10", 50, Float),
    Parm11 = ("parm11", 51, Float),
    Parm12 = ("parm12", 52, Float),
    Parm13 = ("parm13", 53, Float),
    Parm14 = ("parm14", 54, Float),
    Parm15 = ("parm15", 55, Float),
    Parm16 = ("parm16", 56, Float),
    VForward = ("v_forward", 57, Vector),
    VUp = ("v_up", 60, Vector),
    VRight = ("v_right", 63, Vector),
    TraceAllsolid = ("trace_allsolid", 66, Float),
    TraceStartsolid = ("trace_startsolid", 67, Float),
    TraceFraction = ("trace_fraction", 68, Float),
    TraceEndpos = ("trace_endpos", 69, Vector),
    TracePlaneNormal = ("trace_plane_normal", 72, Vector),
    TracePlaneDist = ("trace_plane_dist", 75, Float),
    TraceEnt = ("trace_ent", 76, Entity),
    TraceInopen = ("trace_inopen", 77, Float),
    TraceInwater = ("trace_inwater", 78, Float),
    MsgEntity = ("msg_entity", 79, Entity),
    Main = ("main", 80, Function),
    Startframe = ("StartFrame", 81, Function),
    Playerprethink = ("PlayerPreThink", 82, Function),
    Playerpostthink = ("PlayerPostThink", 83, Function),
    Clientkill = ("ClientKill", 84, Function),
    Clientconnect = ("ClientConnect", 85, Function),
    Putclientinserver = ("PutClientInServer", 86, Function),
    Clientdisconnect = ("ClientDisconnect", 87, Function),
    Setnewparms = ("SetNewParms", 88, Function),
    Setchangeparms = ("SetChangeParms", 89, Function),
}

system_vars! {
    /// QuakeWorld's 102 system fields, slots 0 to 101, in slot order.
    ///
    /// Implements QW-1.4, from `entvars_t` in `QW/server/progdefs.h`: Quake's less
    /// `punchangle` and `idealpitch`, with `lastruntime` after `ltime`.
    QW_SYSTEM_FIELDS;
    /// One QuakeWorld system field; its row of [`QW_SYSTEM_FIELDS`] is [`QwSysField::var`].
    QwSysField;
    Modelindex = ("modelindex", 0, Float),
    Absmin = ("absmin", 1, Vector),
    Absmax = ("absmax", 4, Vector),
    Ltime = ("ltime", 7, Float),
    Lastruntime = ("lastruntime", 8, Float),
    Movetype = ("movetype", 9, Float),
    Solid = ("solid", 10, Float),
    Origin = ("origin", 11, Vector),
    Oldorigin = ("oldorigin", 14, Vector),
    Velocity = ("velocity", 17, Vector),
    Angles = ("angles", 20, Vector),
    Avelocity = ("avelocity", 23, Vector),
    Classname = ("classname", 26, String),
    Model = ("model", 27, String),
    Frame = ("frame", 28, Float),
    Skin = ("skin", 29, Float),
    Effects = ("effects", 30, Float),
    Mins = ("mins", 31, Vector),
    Maxs = ("maxs", 34, Vector),
    Size = ("size", 37, Vector),
    Touch = ("touch", 40, Function),
    Use = ("use", 41, Function),
    Think = ("think", 42, Function),
    Blocked = ("blocked", 43, Function),
    Nextthink = ("nextthink", 44, Float),
    Groundentity = ("groundentity", 45, Entity),
    Health = ("health", 46, Float),
    Frags = ("frags", 47, Float),
    Weapon = ("weapon", 48, Float),
    Weaponmodel = ("weaponmodel", 49, String),
    Weaponframe = ("weaponframe", 50, Float),
    Currentammo = ("currentammo", 51, Float),
    AmmoShells = ("ammo_shells", 52, Float),
    AmmoNails = ("ammo_nails", 53, Float),
    AmmoRockets = ("ammo_rockets", 54, Float),
    AmmoCells = ("ammo_cells", 55, Float),
    Items = ("items", 56, Float),
    Takedamage = ("takedamage", 57, Float),
    Chain = ("chain", 58, Entity),
    Deadflag = ("deadflag", 59, Float),
    ViewOfs = ("view_ofs", 60, Vector),
    Button0 = ("button0", 63, Float),
    Button1 = ("button1", 64, Float),
    Button2 = ("button2", 65, Float),
    Impulse = ("impulse", 66, Float),
    Fixangle = ("fixangle", 67, Float),
    VAngle = ("v_angle", 68, Vector),
    Netname = ("netname", 71, String),
    Enemy = ("enemy", 72, Entity),
    Flags = ("flags", 73, Float),
    Colormap = ("colormap", 74, Float),
    Team = ("team", 75, Float),
    MaxHealth = ("max_health", 76, Float),
    TeleportTime = ("teleport_time", 77, Float),
    Armortype = ("armortype", 78, Float),
    Armorvalue = ("armorvalue", 79, Float),
    Waterlevel = ("waterlevel", 80, Float),
    Watertype = ("watertype", 81, Float),
    IdealYaw = ("ideal_yaw", 82, Float),
    YawSpeed = ("yaw_speed", 83, Float),
    Aiment = ("aiment", 84, Entity),
    Goalentity = ("goalentity", 85, Entity),
    Spawnflags = ("spawnflags", 86, Float),
    Target = ("target", 87, String),
    Targetname = ("targetname", 88, String),
    DmgTake = ("dmg_take", 89, Float),
    DmgSave = ("dmg_save", 90, Float),
    DmgInflictor = ("dmg_inflictor", 91, Entity),
    Owner = ("owner", 92, Entity),
    Movedir = ("movedir", 93, Vector),
    Message = ("message", 96, String),
    Sounds = ("sounds", 97, Float),
    Noise = ("noise", 98, String),
    Noise1 = ("noise1", 99, String),
    Noise2 = ("noise2", 100, String),
    Noise3 = ("noise3", 101, String),
}

/// A game's system globals and fields, the slots its engine and QuakeC share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemDefs {
    globals: &'static [SysVar],
    fields: &'static [SysVar],
    /// Each Quake system global's slot in this game, indexed by its Quake slot (QW-1.5).
    global_slots: &'static [Option<usize>],
    /// Each Quake system field's slot in this game, indexed by its Quake slot (QW-1.5).
    field_slots: &'static [Option<usize>],
}

/// Global slots the Quake-named lookup covers: Quake's system globals end at slot 92 (EDICT-2).
const QUAKE_GLOBALS_END: usize = crate::EDICT_SYS_GLOBALS_END;

/// Field slots the Quake-named lookup covers: Quake's system fields end at slot 105 (EDICT-3).
const QUAKE_FIELDS_END: usize = crate::EDICT_SYS_FIELDS_END;

/// Whether two names are the same bytes, in const evaluation.
const fn same_name(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a, b) {
            ([], []) => return true,
            ([x, rest_a @ ..], [y, rest_b @ ..]) if *x == *y => {
                a = rest_a;
                b = rest_b;
            }
            _ => return false,
        }
    }
}

/// The slot of the variable named `name` in `table`, if it has one.
const fn slot_named(table: &[SysVar], name: &str) -> Option<usize> {
    let mut rest = table;
    while let [var, tail @ ..] = rest {
        if same_name(var.name, name) {
            return Some(var.slot);
        }
        rest = tail;
    }
    None
}

/// For each variable of `quake`, indexed by its slot there, the slot of the same name in
/// `game`: how id's compiler lays out each game's own `progdefs.h` struct, by member name.
#[expect(
    clippy::indexing_slicing,
    reason = "const evaluation only: a Quake slot past N fails the build, never a run"
)]
const fn slots_by_name<const N: usize>(quake: &[SysVar], game: &[SysVar]) -> [Option<usize>; N] {
    let mut slots = [None; N];
    let mut rest = quake;
    while let [var, tail @ ..] = rest {
        slots[var.slot] = slot_named(game, var.name);
        rest = tail;
    }
    slots
}

const QUAKE_GLOBAL_SLOTS: [Option<usize>; QUAKE_GLOBALS_END] =
    slots_by_name(SYSTEM_GLOBALS, SYSTEM_GLOBALS);
const QUAKE_FIELD_SLOTS: [Option<usize>; QUAKE_FIELDS_END] =
    slots_by_name(SYSTEM_FIELDS, SYSTEM_FIELDS);
const QW_GLOBAL_SLOTS: [Option<usize>; QUAKE_GLOBALS_END] =
    slots_by_name(SYSTEM_GLOBALS, QW_SYSTEM_GLOBALS);
const QW_FIELD_SLOTS: [Option<usize>; QUAKE_FIELDS_END] =
    slots_by_name(SYSTEM_FIELDS, QW_SYSTEM_FIELDS);

impl SystemDefs {
    /// Quake's, from `WinQuake/progdefs.q1` (EDICT-2.1, EDICT-3.1).
    pub const QUAKE: Self = Self {
        globals: SYSTEM_GLOBALS,
        fields: SYSTEM_FIELDS,
        global_slots: &QUAKE_GLOBAL_SLOTS,
        field_slots: &QUAKE_FIELD_SLOTS,
    };

    /// QuakeWorld's, from `QW/server/progdefs.h` (QW-1.3, QW-1.4).
    pub const QUAKE_WORLD: Self = Self {
        globals: QW_SYSTEM_GLOBALS,
        fields: QW_SYSTEM_FIELDS,
        global_slots: &QW_GLOBAL_SLOTS,
        field_slots: &QW_FIELD_SLOTS,
    };

    /// The system definitions `game`'s header CRC stands for.
    #[must_use]
    pub const fn of(game: Game) -> Self {
        match game {
            Game::Quake => Self::QUAKE,
            Game::QuakeWorld => Self::QUAKE_WORLD,
        }
    }

    /// The slot this game's system globals give `global`, the Quake global of that name, or
    /// `None` when this game has no such global (QW-1.5): Quake's own slot for Quake.
    #[must_use]
    pub fn global_slot(self, global: SysGlobal) -> Option<usize> {
        self.global_slots.get(global.slot()).copied().flatten()
    }

    /// The slot this game's system fields give `field`, the Quake field of that name, or
    /// `None` when this game has no such field (QW-1.5): Quake's own slot for Quake.
    #[must_use]
    pub fn field_slot(self, field: SysField) -> Option<usize> {
        self.field_slots.get(field.slot()).copied().flatten()
    }

    /// The system globals in slot order.
    #[must_use]
    pub const fn globals(self) -> &'static [SysVar] {
        self.globals
    }

    /// The system fields in slot order.
    #[must_use]
    pub const fn fields(self) -> &'static [SysVar] {
        self.fields
    }

    /// The first global slot after the system globals, `end_sys_globals`: 92 for Quake
    /// (EDICT-2.4), 90 for QuakeWorld (QW-1.3).
    #[must_use]
    pub fn globals_end(self) -> usize {
        Self::end_of(self.globals)
    }

    /// The first field slot after the system fields, `end_sys_fields`, where a mod's own fields
    /// start: 105 for Quake (EDICT-3.2), 102 for QuakeWorld (QW-1.4).
    #[must_use]
    pub fn fields_end(self) -> usize {
        Self::end_of(self.fields)
    }

    /// The slot after the last of `vars`, which are in slot order.
    fn end_of(vars: &[SysVar]) -> usize {
        vars.last()
            .map_or(0, |var| var.slot.saturating_add(var.etype.slot_count()))
    }

    /// The system global at slot `slot`, if one starts there.
    ///
    /// A slot inside a vector global (Quake's `v_forward_y`, slot 60) names none, since no
    /// system global starts there (EDICT-2.1).
    #[must_use]
    #[cfg(test)]
    pub(crate) fn global_at_slot(self, slot: usize) -> Option<&'static SysVar> {
        self.globals.iter().find(|var| var.slot == slot)
    }

    /// The system field at slot `slot`, if one starts there.
    ///
    /// A slot inside a vector field (`origin_y`) names none (EDICT-3.1).
    #[must_use]
    #[cfg(test)]
    pub(crate) fn field_at_slot(self, slot: usize) -> Option<&'static SysVar> {
        self.fields.iter().find(|var| var.slot == slot)
    }

    /// The system global named `name`, if one is.
    ///
    /// The engine never does this (EDICT-2.3); it is for tools over the fixed table.
    #[must_use]
    pub fn global_by_name(self, name: &str) -> Option<&'static SysVar> {
        self.globals.iter().find(|var| var.name == name)
    }

    /// The system field named `name`, if one is.
    ///
    /// The engine never does this (EDICT-3.2); it is for tools over the fixed table.
    #[must_use]
    pub fn field_by_name(self, name: &str) -> Option<&'static SysVar> {
        self.fields.iter().find(|var| var.name == name)
    }

    /// The QuakeC that declares the system globals and fields as id's `defs.qc` does: each
    /// system global, then `void end_sys_globals;`, then each system field, then
    /// `void end_sys_fields;`, in slot order, so a program that starts with it lays them out at
    /// their slots (EDICT-2.1, EDICT-3.1, QW-1.3, QW-1.4). For tools and tests that build a
    /// program the engine accepts; it declares no function bodies.
    #[must_use]
    pub fn defs_source(self) -> String {
        let type_name = |etype: Etype| match etype {
            Etype::Float => "float",
            Etype::Vector => "vector",
            Etype::String => "string",
            Etype::Entity => "entity",
            Etype::Function => "void()",
            Etype::Void | Etype::Field | Etype::Pointer => "void",
        };
        let mut text = String::new();
        for var in self.globals {
            _ = writeln!(text, "{} {};", type_name(var.etype), var.name);
        }
        text.push_str("void end_sys_globals;\n");
        for var in self.fields {
            _ = writeln!(text, ".{} {};", type_name(var.etype), var.name);
        }
        text.push_str("void end_sys_fields;\n");
        text
    }
}
