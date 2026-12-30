// SPDX-License-Identifier: GPL-3.0-or-later

//! The system globals and fields the engine and QuakeC share at fixed slots.
//!
//! The engine reads and writes these as members of a C struct laid over the globals and over
//! each edict's fields, so each one is at a fixed slot and is never looked up by name
//! (EDICT-2, EDICT-3). This module names them with their slots and types, and offers lookup
//! by slot and by name over the fixed tables, for tools and the simulation; the engine's own
//! access is by slot (EDICT-2.3, EDICT-3.2).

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

mod hexen2;
mod name_index;
mod quake;
mod quakeworld;
mod slots;

use qc_progs::Definitions;
use qc_types::Etype;
use std::fmt::Write as _;

pub use hexen2::{
    H2_SYSTEM_FIELDS, H2_V103_SYSTEM_GLOBALS, H2_V111_SYSTEM_GLOBALS, H2_V112_SYSTEM_GLOBALS,
    H2SysField, H2V103SysGlobal, H2V111SysGlobal, H2V112SysGlobal, Hexen2Global,
};
use name_index::NameIndex;
pub use quake::{SYSTEM_FIELDS, SYSTEM_GLOBALS, SysField, SysGlobal};
pub use quakeworld::{QW_SYSTEM_FIELDS, QW_SYSTEM_GLOBALS, QwSysField, QwSysGlobal};
use slots::{slot_named, slots_by_name};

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

static QUAKE_FIELD_NAMES: NameIndex = NameIndex::of(SYSTEM_FIELDS);
static QW_FIELD_NAMES: NameIndex = NameIndex::of(QW_SYSTEM_FIELDS);
static H2_FIELD_NAMES: NameIndex = NameIndex::of(H2_SYSTEM_FIELDS);
static QUAKE_GLOBAL_NAMES: NameIndex = NameIndex::of(SYSTEM_GLOBALS);
static QW_GLOBAL_NAMES: NameIndex = NameIndex::of(QW_SYSTEM_GLOBALS);
static H2_V103_GLOBAL_NAMES: NameIndex = NameIndex::of(H2_V103_SYSTEM_GLOBALS);
static H2_V111_GLOBAL_NAMES: NameIndex = NameIndex::of(H2_V111_SYSTEM_GLOBALS);
static H2_V112_GLOBAL_NAMES: NameIndex = NameIndex::of(H2_V112_SYSTEM_GLOBALS);

/// A game's system globals and fields, the slots its engine and QuakeC share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemDefs<'a> {
    globals: &'static [SysVar],
    fields: &'static [SysVar],
    /// Where each of them is, by its name.
    global_names: &'static NameIndex,
    field_names: &'static NameIndex,
    /// Each Quake system global's slot in this game, indexed by its Quake slot (QW-1.5).
    global_slots: &'static [Option<usize>],
    /// Each Quake system field's slot in this game, indexed by its Quake slot (QW-1.5).
    field_slots: &'static [Option<usize>],
    /// Where a client program has each Quake system global, indexed by its Quake slot: FTE finds
    /// its globals by name (FTEVM-23.5).
    named: Option<&'a [Option<usize>]>,
}

/// Global slots the Quake-named lookup covers: Quake's system globals end at slot 92 (EDICT-2).
const QUAKE_GLOBALS_END: usize = crate::EDICT_SYS_GLOBALS_END;

/// Field slots the Quake-named lookup covers: Quake's system fields end at slot 105 (EDICT-3).
const QUAKE_FIELDS_END: usize = crate::EDICT_SYS_FIELDS_END;

const QUAKE_GLOBAL_SLOTS: [Option<usize>; QUAKE_GLOBALS_END] =
    slots_by_name(SYSTEM_GLOBALS, SYSTEM_GLOBALS);
const QUAKE_FIELD_SLOTS: [Option<usize>; QUAKE_FIELDS_END] =
    slots_by_name(SYSTEM_FIELDS, SYSTEM_FIELDS);
const QW_GLOBAL_SLOTS: [Option<usize>; QUAKE_GLOBALS_END] =
    slots_by_name(SYSTEM_GLOBALS, QW_SYSTEM_GLOBALS);
const QW_FIELD_SLOTS: [Option<usize>; QUAKE_FIELDS_END] =
    slots_by_name(SYSTEM_FIELDS, QW_SYSTEM_FIELDS);
const H2_V103_GLOBAL_SLOTS: [Option<usize>; QUAKE_GLOBALS_END] =
    slots_by_name(SYSTEM_GLOBALS, H2_V103_SYSTEM_GLOBALS);
const H2_V111_GLOBAL_SLOTS: [Option<usize>; QUAKE_GLOBALS_END] =
    slots_by_name(SYSTEM_GLOBALS, H2_V111_SYSTEM_GLOBALS);
const H2_V112_GLOBAL_SLOTS: [Option<usize>; QUAKE_GLOBALS_END] =
    slots_by_name(SYSTEM_GLOBALS, H2_V112_SYSTEM_GLOBALS);
const H2_FIELD_SLOTS: [Option<usize>; QUAKE_FIELDS_END] =
    slots_by_name(SYSTEM_FIELDS, H2_SYSTEM_FIELDS);

impl<'a> SystemDefs<'a> {
    /// Quake's, from `WinQuake/progdefs.q1` (EDICT-2.1, EDICT-3.1).
    pub const QUAKE: Self = Self {
        globals: SYSTEM_GLOBALS,
        fields: SYSTEM_FIELDS,
        global_names: &QUAKE_GLOBAL_NAMES,
        field_names: &QUAKE_FIELD_NAMES,
        global_slots: &QUAKE_GLOBAL_SLOTS,
        field_slots: &QUAKE_FIELD_SLOTS,
        named: None,
    };

    /// QuakeWorld's, from `QW/server/progdefs.h` (QW-1.3, QW-1.4).
    pub const QUAKE_WORLD: Self = Self {
        globals: QW_SYSTEM_GLOBALS,
        fields: QW_SYSTEM_FIELDS,
        global_names: &QW_GLOBAL_NAMES,
        field_names: &QW_FIELD_NAMES,
        global_slots: &QW_GLOBAL_SLOTS,
        field_slots: &QW_FIELD_SLOTS,
        named: None,
    };

    /// Hexen II 1.03's, from uHexen2's `globalvars_v103_t` and `entvars_t` (H2-1.3, H2-1.4).
    pub const HEXEN2_V103: Self = Self {
        globals: H2_V103_SYSTEM_GLOBALS,
        fields: H2_SYSTEM_FIELDS,
        global_names: &H2_V103_GLOBAL_NAMES,
        field_names: &H2_FIELD_NAMES,
        global_slots: &H2_V103_GLOBAL_SLOTS,
        field_slots: &H2_FIELD_SLOTS,
        named: None,
    };

    /// Hexen II 1.11's, from uHexen2's `globalvars_v111_t` and `entvars_t` (H2-1.3, H2-1.4).
    pub const HEXEN2_V111: Self = Self {
        globals: H2_V111_SYSTEM_GLOBALS,
        fields: H2_SYSTEM_FIELDS,
        global_names: &H2_V111_GLOBAL_NAMES,
        field_names: &H2_FIELD_NAMES,
        global_slots: &H2_V111_GLOBAL_SLOTS,
        field_slots: &H2_FIELD_SLOTS,
        named: None,
    };

    /// The mission pack's, from uHexen2's `globalvars_v112_t` and `entvars_t` (H2-1.3,
    /// H2-1.4).
    pub const HEXEN2_V112: Self = Self {
        globals: H2_V112_SYSTEM_GLOBALS,
        fields: H2_SYSTEM_FIELDS,
        global_names: &H2_V112_GLOBAL_NAMES,
        field_names: &H2_FIELD_NAMES,
        global_slots: &H2_V112_GLOBAL_SLOTS,
        field_slots: &H2_FIELD_SLOTS,
        named: None,
    };

    /// The system definitions `definitions` names, the set a header CRC stands for.
    #[must_use]
    pub const fn of(definitions: Definitions) -> Self {
        match definitions {
            Definitions::Quake => Self::QUAKE,
            Definitions::QuakeWorld => Self::QUAKE_WORLD,
            Definitions::Hexen2V103 => Self::HEXEN2_V103,
            Definitions::Hexen2V111 => Self::HEXEN2_V111,
            Definitions::Hexen2V112 => Self::HEXEN2_V112,
        }
    }

    /// These definitions for a program that has each global where `named` says (FTEVM-23.5).
    #[must_use]
    pub(crate) const fn with_named(self, named: &'a [Option<usize>]) -> Self {
        Self {
            named: Some(named),
            ..self
        }
    }

    /// Where the program has the system global named `name`: a fixed slot for a server's program,
    /// and wherever a client program declares it.
    #[must_use]
    pub fn global_slot_named(self, name: &str) -> Option<usize> {
        let slot = self.global_by_name(name)?.slot;
        match self.named {
            Some(named) => named.get(slot).copied().flatten(),
            None => Some(slot),
        }
    }

    /// The slot this game's system globals give `global`, the Quake global of that name, or
    /// `None` when this game has no such global (QW-1.5): Quake's own slot for Quake.
    #[must_use]
    pub fn global_slot(self, global: SysGlobal) -> Option<usize> {
        let slots = self.named.unwrap_or(self.global_slots);
        slots.get(global.slot()).copied().flatten()
    }

    /// The slot this game's system fields give `field`, the Quake field of that name, or
    /// `None` when this game has no such field (QW-1.5): Quake's own slot for Quake.
    #[must_use]
    pub fn field_slot(self, field: SysField) -> Option<usize> {
        self.field_slots.get(field.slot()).copied().flatten()
    }

    /// The slot these definitions give the Hexen II global `global`, or `None` for a game
    /// without it, Quake's and QuakeWorld's (H2-1.3).
    #[must_use]
    pub const fn hexen2_global_slot(self, global: Hexen2Global) -> Option<usize> {
        match self.named {
            // A client program is not Hexen II's.
            Some(_) => None,
            None => slot_named(self.globals, global.name()),
        }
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
    /// (EDICT-2.4), 90 for QuakeWorld (QW-1.3), 104, 105 or 102 for Hexen II's (H2-1.3).
    #[must_use]
    pub fn globals_end(self) -> usize {
        Self::end_of(self.globals)
    }

    /// The first field slot after the system fields, `end_sys_fields`, where a mod's own fields
    /// start: 105 for Quake (EDICT-3.2), 102 for QuakeWorld (QW-1.4), 166 for Hexen II
    /// (H2-1.4).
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
        self.global_names.find(self.globals, name)
    }

    /// The system field named `name`, if one is.
    ///
    /// The engine never does this (EDICT-3.2); it is for tools over the fixed table.
    #[must_use]
    pub fn field_by_name(self, name: &str) -> Option<&'static SysVar> {
        self.field_names.find(self.fields, name)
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
