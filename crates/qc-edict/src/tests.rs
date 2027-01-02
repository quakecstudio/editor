// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for the edict store, citing the EDICT statement each pins.
//!
//! The spawn, remove and reuse rows of `docs/spec/edicts.md` "Allocation and freeing" are the
//! acceptance vectors (EDICT-6, EDICT-7); the layout, numbering, system global and system
//! field rows of "Layout" are here too (EDICT-1, EDICT-2, EDICT-3).

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "test code: a failed unwrap, assert or index is a failed test with a message, and \
              the f64-to-f32 casts reproduce the engine's rounding"
)]

use crate::{Clearings, EdictNumber, Tracking};
use qc_progs::limits::LIMIT_MAX_EDICTS;
use qc_types::{EntityRef, Etype, PointerRef, Slot};

use crate::system::{
    H2_SYSTEM_FIELDS, H2_V103_SYSTEM_GLOBALS, H2_V111_SYSTEM_GLOBALS, H2_V112_SYSTEM_GLOBALS,
    H2SysField, H2V103SysGlobal, H2V111SysGlobal, H2V112SysGlobal, QW_SYSTEM_FIELDS,
    QW_SYSTEM_GLOBALS, QwSysField, QwSysGlobal, SYSTEM_FIELDS, SYSTEM_GLOBALS, SysField, SysGlobal,
    SysVar, SystemDefs,
};
use crate::{
    Allocation, EDICT_FREED_NEXTTHINK, EDICT_HEADER_SIZE, EDICT_MAX_FIELDS, EDICT_SYS_FIELDS_END,
    EDICT_SYS_GLOBALS_END, EdictError, EdictEvent, EdictLayout, EdictStore, LayoutError,
    Protection, QW_EDICT_MAX_FIELDS,
};
use qc_progs::{Definitions, Engine, Game, GameProfile, H2_MAX_TEMP_EDICTS};

/// The id 1.01 field count the spec's vectors use: 105 system fields, no mod fields.
const FIELDS_105: usize = 105;
/// A global slot count that holds the system globals.
const GLOBALS_128: usize = 128;

fn layout_105() -> EdictLayout {
    EdictLayout::new(FIELDS_105, GLOBALS_128, Definitions::Quake)
        .expect("105 fields and 128 globals are valid")
}

fn store(maxclients: usize) -> EdictStore {
    EdictStore::new(layout_105(), maxclients).expect("maxclients in range")
}

// ---- EDICT-1: entity memory and numbering ----

// spec EDICT-1.1: an edict is 96 bytes of header plus 4 bytes per field slot; 105 slots is 516.
// spec EDICT-1.3: the header size is fixed at 96, the 32-bit x86 value.
#[test]
fn edict_size_is_header_plus_fields() {
    let layout = layout_105();
    assert_eq!(EDICT_HEADER_SIZE, 96);
    assert_eq!(layout.entityfields(), 105);
    assert_eq!(layout.edict_size(), 96 + 4 * 105);
    assert_eq!(layout.edict_size(), 516);
}

// spec EDICT-1.4: the array has 600 edicts; num_edicts starts at maxclients + 1 and never
// shrinks.
#[test]
fn array_size_and_num_edicts_start() {
    assert_eq!(LIMIT_MAX_EDICTS, 600);
    let one = store(1);
    assert_eq!(one.num_edicts(), 2);
    let eight = store(8);
    assert_eq!(eight.num_edicts(), 9);
    // Every edict 0..600 exists, free or not (the array holds all of them).
    assert!(one.fields(EdictNumber::new(0)).is_some());
    assert!(one.fields(EdictNumber::new(599)).is_some());
    assert!(one.fields(EdictNumber::new(600)).is_none());
}

// spec EDICT-1.5: an entity value is the edict number times the edict size; edict 3 is 1548,
// edict 0 is 0 (the world).
#[test]
fn entity_value_is_number_times_edict_size() {
    let layout = layout_105();
    assert_eq!(
        layout.entity_value(EdictNumber::new(0)),
        Some(EntityRef::from_bits(0))
    );
    assert_eq!(
        layout.entity_value(EdictNumber::new(3)),
        Some(EntityRef::from_bits(1548))
    );
    assert_eq!(
        layout.entity_value(EdictNumber::new(1)),
        Some(EntityRef::from_bits(516))
    );
}

// spec EDICT-1.6: a pointer to field slot f of edict n is n * edict_size + 96 + 4 * f; slot 46
// of edict 2 is 1032 + 96 + 184 = 1312.
#[test]
fn pointer_value_adds_header_and_field_offset() {
    let layout = layout_105();
    let pointer = layout
        .pointer_value(EdictNumber::new(2), 46)
        .expect("slot 46 exists");
    assert_eq!(pointer.bits(), 1032 + 96 + 184);
    assert_eq!(pointer.bits(), 1312);
    // A slot not below entityfields names no pointer.
    assert!(layout.pointer_value(EdictNumber::new(2), 105).is_none());
}

// spec EDICT-1.6: a pointer value inverts to its edict and field slot; a negative value, one
// in the header, one off a slot boundary or one past the fields names none
#[test]
fn pointer_slot_inverts_pointer_value() {
    let layout = layout_105();
    let pointer = layout.pointer_value(EdictNumber::new(2), 46).unwrap();
    assert_eq!(
        layout.pointer_slot(pointer),
        Some((EdictNumber::new(2), 46))
    );
    assert_eq!(
        layout.pointer_slot(layout.pointer_value(EdictNumber::new(0), 0).unwrap()),
        Some((EdictNumber::new(0), 0))
    );
    assert_eq!(
        layout.pointer_slot(layout.pointer_value(EdictNumber::new(7), 104).unwrap()),
        Some((EdictNumber::new(7), 104))
    );
    for bits in [-1, -516, 516 + 95, 516 + 96 + 2, 516 + 96 + 4 * 105] {
        assert_eq!(
            layout.pointer_slot(PointerRef::from_bits(bits)),
            None,
            "{bits}"
        );
    }
}

// spec EDICT-5.1: the clients are edicts 1 to maxclients
#[test]
fn clients_are_edicts_one_to_maxclients() {
    let four = store(4);
    assert!(!four.is_client(EdictNumber::new(0)));
    assert!(four.is_client(EdictNumber::new(1)) && four.is_client(EdictNumber::new(4)));
    assert!(!four.is_client(EdictNumber::new(5)));
    assert!(!store(0).is_client(EdictNumber::new(1)));
}

// spec EDICT-1.7: EDICT_NUM fails "bad number <n>" for n negative or >= 600; 599 is edict 599.
#[test]
fn edict_num_rejects_out_of_range() {
    let store = store(1);
    assert_eq!(
        store.edict_num(600),
        Err(EdictError::BadNumber { number: 600 })
    );
    assert_eq!(
        store.edict_num(-1),
        Err(EdictError::BadNumber { number: -1 })
    );
    assert_eq!(store.edict_num(599), Ok(EntityRef::from_bits(599 * 516)));
}

// spec EDICT-1.7: NUM_FOR_EDICT fails "bad pointer" for a value at or above num_edicts.
#[test]
fn num_for_edict_rejects_at_or_above_num_edicts() {
    let store = store(1); // num_edicts is 2
    let at_num_edicts = store
        .layout()
        .entity_value(EdictNumber::new(2))
        .expect("edict 2 value");
    assert_eq!(
        store.num_for_edict(at_num_edicts),
        Err(EdictError::BadPointer)
    );
    let below = store
        .layout()
        .entity_value(EdictNumber::new(1))
        .expect("edict 1 value");
    assert_eq!(store.num_for_edict(below), Ok(EdictNumber::new(1)));
}

// spec EDICT-1.7: the messages are id's "EDICT_NUM: bad number 600" and
// "NUM_FOR_EDICT: bad pointer".
#[test]
fn numbering_error_messages_match_id() {
    assert_eq!(
        EdictError::BadNumber { number: 600 }.to_string(),
        "EDICT_NUM: bad number 600"
    );
    assert_eq!(
        EdictError::BadPointer.to_string(),
        "NUM_FOR_EDICT: bad pointer"
    );
    assert_eq!(
        EdictError::NoFreeEdicts.to_string(),
        "ED_Alloc: no free edicts"
    );
}

// spec EDICT-1.8: every map gets a zero-filled array, no edict free, num_edicts maxclients + 1.
#[test]
fn fresh_store_is_zero_filled_and_in_use() {
    let store = store(1);
    assert_eq!(store.num_edicts(), 2);
    for number in 0..LIMIT_MAX_EDICTS {
        assert_eq!(
            store.is_free(EdictNumber::new(number)),
            Some(false),
            "edict {number} free flag"
        );
        assert!(
            store
                .fields(EdictNumber::new(number))
                .expect("edict exists")
                .iter()
                .all(|s| *s == Slot::ZERO),
            "edict {number} not zero-filled"
        );
    }
}

// spec EDICT-1.9: a value names edict n when it is n * edict_size for whole n in 0..600,
// whether or not n is below num_edicts or free; any other value names none.
#[test]
fn entity_value_names_an_edict_only_on_a_whole_multiple() {
    let store = store(1); // num_edicts is 2
    // Edict 10 names an edict even though it is at or above num_edicts.
    assert_eq!(
        store.edict_number(EntityRef::from_bits(10 * 516)),
        Some(EdictNumber::new(10))
    );
    // Edict 599 names one; 600 does not (past the array).
    assert_eq!(
        store.edict_number(EntityRef::from_bits(599 * 516)),
        Some(EdictNumber::new(599))
    );
    assert_eq!(store.edict_number(EntityRef::from_bits(600 * 516)), None);
    // A value that is not a whole multiple names none.
    assert_eq!(store.edict_number(EntityRef::from_bits(4)), None);
    // A negative value names none.
    assert_eq!(store.edict_number(EntityRef::from_bits(-1)), None);
}

// ---- EDICT-2: system globals ----

// spec EDICT-2.1, EDICT-3.1: the defs source declares each system global, then each field, in
// slot order, each run closed by its end marker
#[test]
fn the_defs_source_declares_the_tables_in_order() {
    let text = SystemDefs::QUAKE.defs_source();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), SYSTEM_GLOBALS.len() + SYSTEM_FIELDS.len() + 2);
    let names: Vec<String> = SYSTEM_GLOBALS
        .iter()
        .map(|var| format!(" {};", var.name))
        .chain(std::iter::once(" end_sys_globals;".to_owned()))
        .chain(SYSTEM_FIELDS.iter().map(|var| format!(" {};", var.name)))
        .chain(std::iter::once(" end_sys_fields;".to_owned()))
        .collect();
    for (line, name) in lines.iter().zip(&names) {
        assert!(line.ends_with(name.as_str()), "{line} is not {name}");
    }
    let fields = lines.iter().skip(SYSTEM_GLOBALS.len() + 1);
    assert!(
        fields
            .take(SYSTEM_FIELDS.len())
            .all(|line| line.starts_with('.'))
    );
    assert!(text.contains("\nfloat time;\n"), "a global with its type");
    assert!(
        text.contains("\n.vector origin;\n"),
        "a field with its type"
    );
    assert!(text.contains("\n.void() think;\n"), "a function field");
}

// spec EDICT-2.1: each named system global is the table's row, in slot order
// spec EDICT-3.1: and each named system field
#[test]
fn the_named_system_variables_are_the_tables_rows() {
    let globals: Vec<_> = SysGlobal::ALL.iter().map(|g| g.var()).collect();
    assert_eq!(globals, SYSTEM_GLOBALS);
    let fields: Vec<_> = SysField::ALL.iter().map(|f| f.var()).collect();
    assert_eq!(fields, SYSTEM_FIELDS);
    assert_eq!(
        (SysGlobal::SelfEntity.slot(), SysGlobal::SelfEntity.name()),
        (28, "self")
    );
    assert_eq!(
        (SysField::Origin.slot(), SysField::Origin.name()),
        (10, "origin")
    );
    assert_eq!(SysGlobal::Time.var().etype, Etype::Float);
}

// spec EDICT-2.1: the 64 system globals at slots 28 to 91, with these names and types.
#[test]
fn system_globals_are_the_slots_of_edict_2_1() {
    // 54 named globals span the 64 slots 28 to 91 (five are vectors of 3 slots each).
    assert_eq!(SYSTEM_GLOBALS.len(), 54);
    let slots: usize = SYSTEM_GLOBALS.iter().map(|v| v.etype.slot_count()).sum();
    assert_eq!(slots, 64);
    assert_eq!(
        SystemDefs::QUAKE
            .global_by_name("self")
            .map(|v| (v.slot, v.etype)),
        Some((28, Etype::Entity))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .global_by_name("time")
            .map(|v| (v.slot, v.etype)),
        Some((31, Etype::Float))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .global_by_name("parm1")
            .map(|v| (v.slot, v.etype)),
        Some((43, Etype::Float))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .global_by_name("trace_ent")
            .map(|v| (v.slot, v.etype)),
        Some((78, Etype::Entity))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .global_by_name("SetChangeParms")
            .map(|v| (v.slot, v.etype)),
        Some((91, Etype::Function))
    );
    // The last system global is at slot 91; none is below 28 or above 91.
    assert!(SYSTEM_GLOBALS.iter().all(|v| v.slot >= 28 && v.slot <= 91));
    assert_eq!(
        SystemDefs::QUAKE.global_at_slot(28).map(|v| v.name),
        Some("self")
    );
    assert_eq!(
        SystemDefs::QUAKE.global_at_slot(91).map(|v| v.name),
        Some("SetChangeParms")
    );
}

// spec EDICT-2.2: end_sys_globals (slot 92) is not a system global; the engine does not use it.
#[test]
fn end_sys_globals_is_not_a_system_global() {
    assert_eq!(EDICT_SYS_GLOBALS_END, 92);
    assert!(SystemDefs::QUAKE.global_at_slot(92).is_none());
    assert!(
        SystemDefs::QUAKE
            .global_by_name("end_sys_globals")
            .is_none()
    );
}

// spec EDICT-2.3: the system globals are these slots whatever the progs' names say; they are
// never resolved by name. The table is fixed, independent of any progs.
#[test]
fn system_globals_are_fixed_by_slot() {
    // global_at_slot does not consult a progs; it is the fixed table of EDICT-2.1.
    for var in SYSTEM_GLOBALS {
        assert_eq!(SystemDefs::QUAKE.global_at_slot(var.slot), Some(var));
    }
    // A slot inside a vector global names none (v_forward is 59; 60 is its y component).
    assert!(SystemDefs::QUAKE.global_at_slot(60).is_none());
}

// spec EDICT-2.4: a progs with fewer than 92 global slots cannot hold the system globals and
// is refused with a typed error.
#[test]
fn too_few_globals_is_refused() {
    let err = EdictLayout::new(FIELDS_105, 91, Definitions::Quake).unwrap_err();
    assert_eq!(
        err,
        LayoutError::GlobalsTooFew {
            globals: 91,
            needed: EDICT_SYS_GLOBALS_END
        }
    );
    // 92 is enough.
    assert!(EdictLayout::new(FIELDS_105, 92, Definitions::Quake).is_ok());
}

// ---- EDICT-3: system fields ----

// spec EDICT-3.1: the 105 system fields at slots 0 to 104, with these names and types.
#[test]
fn system_fields_are_the_slots_of_edict_3_1() {
    // 77 named fields span the 105 slots 0 to 104 (the vectors take 3 slots each).
    assert_eq!(SYSTEM_FIELDS.len(), 77);
    let slots: usize = SYSTEM_FIELDS.iter().map(|v| v.etype.slot_count()).sum();
    assert_eq!(slots, 105);
    assert_eq!(
        SystemDefs::QUAKE
            .field_by_name("modelindex")
            .map(|v| (v.slot, v.etype)),
        Some((0, Etype::Float))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .field_by_name("origin")
            .map(|v| (v.slot, v.etype)),
        Some((10, Etype::Vector))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .field_by_name("think")
            .map(|v| (v.slot, v.etype)),
        Some((44, Etype::Function))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .field_by_name("nextthink")
            .map(|v| (v.slot, v.etype)),
        Some((46, Etype::Float))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .field_by_name("flags")
            .map(|v| (v.slot, v.etype)),
        Some((76, Etype::Float))
    );
    assert_eq!(
        SystemDefs::QUAKE
            .field_by_name("noise3")
            .map(|v| (v.slot, v.etype)),
        Some((104, Etype::String))
    );
    assert_eq!(
        SystemDefs::QUAKE.field_at_slot(10).map(|v| v.name),
        Some("origin")
    );
    // A slot inside a vector field names none (origin is 10; 11 is its y component).
    assert!(SystemDefs::QUAKE.field_at_slot(11).is_none());
}

// spec EDICT-3.2: end_sys_fields (slot 105) is the engine's boundary; a mod's fields follow
// from 105, and the engine never looks a system field up by name.
#[test]
fn system_fields_end_at_105() {
    assert_eq!(EDICT_SYS_FIELDS_END, 105);
    assert!(SystemDefs::QUAKE.field_at_slot(105).is_none());
    // The system fields never pass slot 104.
    assert!(SYSTEM_FIELDS.iter().all(|v| v.slot <= 104));
}

// spec EDICT-2.1, EDICT-3.1, QW-1.3, H2-1.3: each system global and field of each game is found by its own
// name, and no other name finds one
#[test]
fn a_system_variable_is_found_by_its_name() {
    for defs in [
        SystemDefs::QUAKE,
        SystemDefs::QUAKE_WORLD,
        SystemDefs::HEXEN2_V103,
        SystemDefs::HEXEN2_V111,
        SystemDefs::HEXEN2_V112,
    ] {
        for var in defs.fields() {
            assert_eq!(defs.field_by_name(var.name), Some(var));
        }
        for var in defs.globals() {
            assert_eq!(defs.global_by_name(var.name), Some(var));
        }
        for name in ["", "Origin", "origin_x", "end_sys_fields", "no_such_name"] {
            assert_eq!(defs.field_by_name(name), None);
            assert_eq!(defs.global_by_name(name), None);
        }
    }
}

// spec EDICT-3.3: a progs whose entityfields is below 105 cannot hold the system fields and is
// refused with a typed error.
#[test]
fn too_few_fields_is_refused() {
    let err = EdictLayout::new(104, GLOBALS_128, Definitions::Quake).unwrap_err();
    assert_eq!(
        err,
        LayoutError::FieldsTooFew {
            fields: 104,
            needed: EDICT_SYS_FIELDS_END
        }
    );
    assert!(EdictLayout::new(105, GLOBALS_128, Definitions::Quake).is_ok());
}

// spec EDICT-3.4: non-system fields the engine reads are found by exact name over the field
// definitions; the fixed table has no gravity or items2.
#[test]
fn non_system_fields_are_not_in_the_fixed_table() {
    assert!(SystemDefs::QUAKE.field_by_name("gravity").is_none());
    assert!(SystemDefs::QUAKE.field_by_name("items2").is_none());
}

// ---- EDICT-6: allocation (spawn) ----

// spec EDICT-6.2: with nothing to reuse, spawn takes num_edicts and grows it; two spawns from
// a fresh map give edicts 2 and 3 and num_edicts 4.
#[test]
fn alloc_after_the_clients_grows_num_edicts() {
    let mut store = store(1);
    assert_eq!(store.alloc(1.0), Ok(Allocation::Free(EdictNumber::new(2))));
    assert_eq!(store.alloc(1.0), Ok(Allocation::Free(EdictNumber::new(3))));
    assert_eq!(store.num_edicts(), 4);
}

// spec EDICT-6.4: an edict freed while freetime is below 2 can be reused at once.
// (EDICT-8.7, the map-spawn consequence, is the preview host's; the rule here is EDICT-6.4.)
#[test]
fn alloc_reuses_in_the_first_seconds() {
    let mut store = store(1);
    assert_eq!(store.alloc(1.0), Ok(Allocation::Free(EdictNumber::new(2))));
    assert_eq!(store.alloc(1.0), Ok(Allocation::Free(EdictNumber::new(3))));
    store.free(EdictNumber::new(2), 1.0); // freetime 1, below 2
    assert_eq!(store.alloc(1.0), Ok(Allocation::Free(EdictNumber::new(2)))); // reused at once
}

// spec EDICT-6.1: allocation scans from maxclients + 1 and takes the lowest qualifying edict.
#[test]
fn alloc_takes_the_lowest_qualifying_edict() {
    let mut store = store(4); // clients 1..4, num_edicts 5
    for expected in 5..=8 {
        assert_eq!(
            store.alloc(10.0),
            Ok(Allocation::Free(EdictNumber::new(expected)))
        );
    }
    store.free(EdictNumber::new(8), 10.0);
    store.free(EdictNumber::new(6), 10.0);
    // At 11.0 both 6 and 8 are old enough; the lower, 6, is taken.
    assert_eq!(store.alloc(11.0), Ok(Allocation::Free(EdictNumber::new(6))));
}

// spec EDICT-6.3: the reuse delay is strict in double precision; 0.5 later is not reused, 0.6
// is. spec EDICT-6.1: an edict freed 0 seconds ago is not reused while in the window.
#[test]
fn alloc_waits_more_than_half_a_second() {
    let mut store = store(1);
    assert_eq!(store.alloc(5.0), Ok(Allocation::Free(EdictNumber::new(2))));
    store.free(EdictNumber::new(2), 5.0); // freetime 5
    assert_eq!(store.alloc(5.0), Ok(Allocation::Free(EdictNumber::new(3)))); // edict 2 freed 0 seconds ago, not reused
    assert_eq!(store.alloc(5.5), Ok(Allocation::Free(EdictNumber::new(4)))); // exactly 0.5 is not more than 0.5
    assert_eq!(store.alloc(5.6), Ok(Allocation::Free(EdictNumber::new(2)))); // 0.6 > 0.5, edict 2 reused
}

// spec EDICT-6.4: freetime of exactly 2 is not below 2, so the half-second delay applies.
#[test]
fn alloc_waits_from_time_2() {
    let mut store = store(1);
    assert_eq!(store.alloc(2.0), Ok(Allocation::Free(EdictNumber::new(2))));
    store.free(EdictNumber::new(2), 2.0); // freetime 2, not below 2
    assert_eq!(store.alloc(2.0), Ok(Allocation::Free(EdictNumber::new(3)))); // 0 seconds is not more than 0.5
}

// spec EDICT-6.3: freetime is an f32, so 100000.3 rounds to 100000.296875 and the measured
// delay differs slightly. spec EDICT-7.1: free sets freetime to the clock rounded to f32.
#[test]
fn alloc_freetime_is_rounded_to_f32() {
    let mut store = store(1);
    assert_eq!(
        store.alloc(100_000.3),
        Ok(Allocation::Free(EdictNumber::new(2)))
    );
    store.free(EdictNumber::new(2), 100_000.3);
    // 100000.3 rounds to 100000.296875 in f32 (EDICT-6.3): compare the exact f32 of the clock.
    assert_eq!(
        store.freetime(EdictNumber::new(2)),
        Some(100_000.3_f64 as f32)
    );
    // At 100000.8 the edict was freed 0.503125 seconds ago, so it is reused.
    assert_eq!(
        store.alloc(100_000.8),
        Ok(Allocation::Free(EdictNumber::new(2)))
    );
}

// spec EDICT-6.2: once num_edicts is 600 and nothing qualifies, spawn fails with
// "ED_Alloc: no free edicts".
#[test]
fn alloc_fails_at_600() {
    let mut store = store(1);
    // Spawn edicts 2..599 inclusive: 598 spawns, num_edicts becomes 600.
    for _ in 0..598 {
        _ = store.alloc(10.0).expect("spawn below 600");
    }
    assert_eq!(store.num_edicts(), 600);
    assert_eq!(store.alloc(10.0), Err(EdictError::NoFreeEdicts));
}

// spec EDICT-6.2: even with a free edict that is too recently freed, spawn at 600 fails; once
// the delay passes, it reuses that edict.
#[test]
fn alloc_at_600_waits_for_the_delay() {
    let mut store = store(1);
    for _ in 0..598 {
        _ = store.alloc(10.0).expect("spawn below 600");
    }
    store.free(EdictNumber::new(300), 10.0); // freetime 10
    // At 10.2 edict 300 was freed 0.2 seconds ago: not old enough, and num_edicts is 600.
    assert_eq!(store.alloc(10.2), Err(EdictError::NoFreeEdicts));
    // At 10.6 it is 0.6 seconds, old enough: reused.
    assert_eq!(
        store.alloc(10.6),
        Ok(Allocation::Free(EdictNumber::new(300)))
    );
}

// spec EDICT-6.5: the edict handed out is zero-filled with its free flag cleared, its header
// otherwise left as it was including freetime.
#[test]
fn alloc_clears_fields_but_keeps_freetime() {
    let mut store = store(1);
    assert_eq!(store.alloc(3.0), Ok(Allocation::Free(EdictNumber::new(2))));
    // Dirty every field slot.
    for slot in 0..105 {
        store
            .set_field(EdictNumber::new(2), slot, Slot::from_f32(7.0))
            .unwrap();
    }
    store.free(EdictNumber::new(2), 3.25); // freetime 3.25
    // At 4.0 the edict is reused: fields all 0, freetime still 3.25.
    assert_eq!(store.alloc(4.0), Ok(Allocation::Free(EdictNumber::new(2))));
    assert!(
        store
            .fields(EdictNumber::new(2))
            .unwrap()
            .iter()
            .all(|s| *s == Slot::ZERO)
    );
    assert_eq!(store.freetime(EdictNumber::new(2)), Some(3.25));
    assert_eq!(store.is_free(EdictNumber::new(2)), Some(false));
}

// spec EDICT-6.6: spawn returns the new edict's entity value (via its number and the layout).
#[test]
fn alloc_number_maps_to_its_entity_value() {
    let mut store = store(1);
    let number = store.alloc(1.0).expect("spawn").number();
    let value = store.edict_num(number.to_i32().unwrap()).expect("value");
    assert_eq!(value, EntityRef::from_bits(2 * 516));
}

// spec EDICT-5.3: a client edict is never handed out by allocation; the scan starts after the
// clients. (The store models maxclients + 1 as the scan start of EDICT-6.1.)
#[test]
fn client_edicts_are_never_reused() {
    let mut store = store(8); // clients 1..8, num_edicts 9
    store.free(EdictNumber::new(3), 1.0); // free a client's edict
    // The next spawn is edict 9, not the freed client edict 3.
    assert_eq!(store.alloc(1.0), Ok(Allocation::Free(EdictNumber::new(9))));
}

// ---- EDICT-7: freeing (remove) ----

// spec EDICT-7.1: free sets the free flag, freetime to the clock, zeroes the named fields and
// sets nextthink to -1.
// spec EDICT-7.2: every other field keeps its value.
#[test]
fn free_clears_some_fields_and_keeps_the_rest() {
    let mut store = store(1);
    assert_eq!(store.alloc(3.0), Ok(Allocation::Free(EdictNumber::new(2))));
    for slot in 0..105 {
        store
            .set_field(EdictNumber::new(2), slot, Slot::from_f32(7.0))
            .unwrap();
    }
    store.free(EdictNumber::new(2), 3.25);
    assert_eq!(store.is_free(EdictNumber::new(2)), Some(true));
    assert_eq!(store.freetime(EdictNumber::new(2)), Some(3.25));
    // Zeroed: modelindex 0, solid 9, origin 10-12, angles 19-21, model 29, frame 30, skin 31,
    // takedamage 59, colormap 77.
    for slot in [0_usize, 9, 10, 11, 12, 19, 20, 21, 29, 30, 31, 59, 77] {
        assert_eq!(
            store.field(EdictNumber::new(2), slot),
            Some(Slot::ZERO),
            "slot {slot} should be 0"
        );
    }
    // nextthink (46) is -1.
    assert_eq!(
        store.field(EdictNumber::new(2), 46),
        Some(Slot::from_f32(-1.0))
    );
    // Everything else keeps 7, e.g. classname 28, health 48, owner 95, absmin 1, absmax 4.
    for slot in [1_usize, 4, 28, 48, 95, 104] {
        assert_eq!(
            store.field(EdictNumber::new(2), slot),
            Some(Slot::from_f32(7.0)),
            "slot {slot} should keep its value"
        );
    }
}

// spec EDICT-7.3: num_edicts does not shrink when an edict is freed.
#[test]
fn free_does_not_shrink_num_edicts() {
    let mut store = store(1);
    _ = store.alloc(1.0).expect("spawn").number();
    _ = store.alloc(1.0).expect("spawn").number();
    assert_eq!(store.num_edicts(), 4);
    store.free(EdictNumber::new(2), 1.0);
    assert_eq!(store.num_edicts(), 4);
}

// spec EDICT-7.4: freeing an already-free edict does it all again, moving freetime later and
// restarting the reuse delay.
#[test]
fn free_again_moves_freetime_and_restarts_the_delay() {
    let mut store = store(1);
    _ = store.alloc(3.0).expect("spawn edict 2");
    _ = store.alloc(3.0).expect("spawn edict 3");
    store.free(EdictNumber::new(2), 4.0); // freetime 4
    store.free(EdictNumber::new(2), 4.4); // freed again: freetime 4.4, delay restarts
    assert_eq!(store.freetime(EdictNumber::new(2)), Some(4.4));
    // At 4.6 only 0.2 seconds have passed since 4.4, so edict 2 is not reused, and edict 3 is
    // in use, so allocation takes num_edicts (4).
    assert_eq!(store.alloc(4.6), Ok(Allocation::Free(EdictNumber::new(4))));
    // At 5.0, 0.6 seconds since 4.4: edict 2 is reused.
    assert_eq!(store.alloc(5.0), Ok(Allocation::Free(EdictNumber::new(2))));
}

// spec EDICT-7.1: clear_edict (ED_ClearEdict) zeroes the fields and clears the free flag, the
// inverse the allocator uses on reuse.
#[test]
fn clear_edict_zeroes_fields_and_clears_free() {
    let mut store = store(1);
    _ = store.alloc(1.0).expect("spawn edict 2");
    for slot in 0..105 {
        store
            .set_field(EdictNumber::new(2), slot, Slot::from_f32(7.0))
            .unwrap();
    }
    store.free(EdictNumber::new(2), 1.0);
    store.clear_edict(EdictNumber::new(2));
    assert_eq!(store.is_free(EdictNumber::new(2)), Some(false));
    assert!(
        store
            .fields(EdictNumber::new(2))
            .unwrap()
            .iter()
            .all(|s| *s == Slot::ZERO)
    );
}

// spec H2-5.4: every clearing of an edict counts, by an allocation or by itself; freeing does
// not, and a copy keeps the count
#[test]
fn clearings_count_each_clearing() {
    let mut store = store(1);
    let two = EdictNumber::new(2);
    assert_eq!(store.clearings(two), Some(Clearings::default()));
    assert_eq!(store.clearings(EdictNumber::new(LIMIT_MAX_EDICTS)), None);
    _ = store.alloc(1.0).expect("spawn edict 2");
    let first = store.clearings(two).unwrap();
    assert_ne!(first, Clearings::default());
    store.free(two, 1.0);
    assert_eq!(store.clearings(two), Some(first));
    store.clear_edict(two);
    let second = store.clearings(two).unwrap();
    assert_ne!(second, first);
    let mut copy = store.clone();
    assert_eq!(copy.clearings(two), Some(second));
    copy.clear_edict(two);
    copy.clone_from(&store);
    assert_eq!(copy.clearings(two), Some(second));
}

// ---- store housekeeping ----

#[test]
fn bad_maxclients_is_refused() {
    let err = EdictStore::new(layout_105(), 17).unwrap_err();
    assert_eq!(
        err,
        EdictError::BadMaxclients {
            maxclients: 17,
            most: 16,
        }
    );
    // 0 (the VM test environment) and 16 are accepted.
    assert!(EdictStore::new(layout_105(), 0).is_ok());
    assert!(EdictStore::new(layout_105(), 16).is_ok());
}

#[test]
fn field_access_by_offset_rejects_out_of_range() {
    let mut store = store(1);
    store
        .set_field(EdictNumber::new(2), 104, Slot::from_f32(1.0))
        .unwrap();
    assert_eq!(
        store.field(EdictNumber::new(2), 104),
        Some(Slot::from_f32(1.0))
    );
    // Slot 105 does not exist on a 105-field progs.
    assert_eq!(
        store.set_field(EdictNumber::new(2), 105, Slot::from_f32(1.0)),
        Err(EdictError::NoField {
            number: EdictNumber::new(2),
            field: 105
        })
    );
    assert_eq!(
        EdictError::NoField {
            number: EdictNumber::new(2),
            field: 105
        }
        .to_string(),
        "edict 2 has no field slot 105"
    );
    assert_eq!(store.field(EdictNumber::new(2), 105), None);
    // Edict 600 does not exist.
    assert_eq!(store.field(EdictNumber::new(600), 0), None);
}

// spec EDICT-2.4, EDICT-3.3, EDICT-3.5: each LayoutError prints the count and the limit it
// broke, so a reader sees why the progs was refused.
#[test]
fn layout_error_messages() {
    let globals = LayoutError::GlobalsTooFew {
        globals: 10,
        needed: EDICT_SYS_GLOBALS_END,
    };
    assert_eq!(
        globals.to_string(),
        format!(
            "progs.dat has 10 global slots, fewer than the {EDICT_SYS_GLOBALS_END} the system \
             globals need"
        )
    );
    let fields = LayoutError::FieldsTooFew {
        fields: 3,
        needed: EDICT_SYS_FIELDS_END,
    };
    assert_eq!(
        fields.to_string(),
        format!(
            "progs.dat has 3 field slots, fewer than the {EDICT_SYS_FIELDS_END} the system \
             fields need"
        )
    );
    let many = LayoutError::FieldsTooMany {
        fields: 9_000_000,
        most: EDICT_MAX_FIELDS,
    };
    assert_eq!(
        many.to_string(),
        format!(
            "progs.dat has 9000000 field slots, more than the {EDICT_MAX_FIELDS} an entity \
             value can address"
        )
    );
}

// spec EDICT-1.7, EDICT-6.2, EDICT-5.1: each EdictError prints id's message with its number.
#[test]
fn edict_error_messages() {
    assert_eq!(
        EdictError::BadNumber { number: -3 }.to_string(),
        "EDICT_NUM: bad number -3"
    );
    assert_eq!(
        EdictError::BadPointer.to_string(),
        "NUM_FOR_EDICT: bad pointer"
    );
    assert_eq!(
        EdictError::NoFreeEdicts.to_string(),
        "ED_Alloc: no free edicts"
    );
    assert_eq!(
        EdictError::BadMaxclients {
            maxclients: 20,
            most: 16,
        }
        .to_string(),
        "maxclients 20 is not 0 to 16"
    );
}

// spec EDICT-3.5: a field count above EDICT_MAX_FIELDS (894760) is refused with FieldsTooMany,
// the guard that keeps the edict size inside an i32 entity value; the limit itself is allowed.
#[test]
fn too_many_fields_at_the_limit() {
    assert_eq!(EDICT_MAX_FIELDS, 894_760);
    assert!(EdictLayout::new(EDICT_MAX_FIELDS, GLOBALS_128, Definitions::Quake).is_ok());
    let err = EdictLayout::new(EDICT_MAX_FIELDS + 1, GLOBALS_128, Definitions::Quake).unwrap_err();
    assert_eq!(
        err,
        LayoutError::FieldsTooMany {
            fields: EDICT_MAX_FIELDS + 1,
            most: EDICT_MAX_FIELDS
        }
    );
}

// spec EDICT-1.1: for_progs reads entityfields and the global slot count from a loaded progs
// and computes the same layout as EdictLayout::new.
#[test]
fn for_progs_matches_new() {
    use qc_progs::{Progs, ProgsFile, write};
    let file = ProgsFile {
        entityfields: i32::try_from(FIELDS_105).unwrap(),
        globals: vec![Slot::ZERO; GLOBALS_128],
        ..ProgsFile::default()
    };
    let bytes = write(&file).unwrap();
    let progs = Progs::read(&bytes).unwrap();
    let from_progs = EdictLayout::for_progs(&progs).unwrap();
    assert_eq!(from_progs, layout_105());
    assert_eq!(from_progs.entityfields(), FIELDS_105);
}

// spec EDICT-1.6: pointer_value is None for a field slot not below entityfields, and a valid
// slot gives number * edict_size + 96 + 4 * field.
#[test]
fn pointer_value_bounds() {
    let layout = layout_105();
    // Field 105 is not below entityfields (105): None.
    assert_eq!(layout.pointer_value(EdictNumber::new(1), 105), None);
    // Field 0 of edict 1: 1 * 516 + 96 + 0 = 612.
    assert_eq!(
        layout
            .pointer_value(EdictNumber::new(1), 0)
            .map(|p| p.bits()),
        Some(612)
    );
    // Field 2 of edict 0: 0 + 96 + 8 = 104.
    assert_eq!(
        layout
            .pointer_value(EdictNumber::new(0), 2)
            .map(|p| p.bits()),
        Some(104)
    );
}

// spec EDICT-1.9: edict_number names an edict only for a value that is a whole non-negative
// multiple of the edict size below LIMIT_MAX_EDICTS; a value for edict LIMIT_MAX_EDICTS or
// above names none.
#[test]
fn edict_number_rejects_out_of_range() {
    let layout = layout_105();
    let size = layout.edict_size();
    let layout = EdictStore::new(layout, 1).unwrap();
    // Edict 0 and edict 1 are in range.
    assert_eq!(
        layout.edict_number(EntityRef::from_bits(0)),
        Some(EdictNumber::new(0))
    );
    assert_eq!(
        layout.edict_number(EntityRef::from_bits(size)),
        Some(EdictNumber::new(1))
    );
    // Edict LIMIT_MAX_EDICTS is out of range.
    let max = i32::try_from(LIMIT_MAX_EDICTS).unwrap();
    assert_eq!(layout.edict_number(EntityRef::from_bits(size * max)), None);
    // A value that is not a whole multiple names no edict.
    assert_eq!(layout.edict_number(EntityRef::from_bits(size + 1)), None);
}

// spec EDICT-1.2: freetime reports the server time an edict was last freed, rounded to f32,
// and None for a number the array does not hold.
#[test]
fn freetime_reports_the_free_clock() {
    let mut store = store(1);
    _ = store.alloc(1.0).unwrap().number(); // edict 2
    assert_eq!(store.freetime(EdictNumber::new(2)), Some(0.0));
    store.free(EdictNumber::new(2), 3.5);
    assert_eq!(store.freetime(EdictNumber::new(2)), Some(3.5));
    assert_eq!(store.freetime(EdictNumber::new(LIMIT_MAX_EDICTS)), None);
}

// spec EDICT-1.4: fields and fields_mut give the edict's whole slot array, and None for a
// number the array does not hold; a write through fields_mut is read back through fields.
#[test]
fn fields_and_fields_mut() {
    let mut store = store(1);
    assert_eq!(
        store.fields(EdictNumber::new(0)).map(<[Slot]>::len),
        Some(FIELDS_105)
    );
    {
        let slots = store.fields_mut(EdictNumber::new(0)).unwrap();
        slots[4] = Slot::from_f32(9.0);
    }
    assert_eq!(
        store.fields(EdictNumber::new(0)).unwrap()[4],
        Slot::from_f32(9.0)
    );
    assert_eq!(store.fields(EdictNumber::new(LIMIT_MAX_EDICTS)), None);
    assert_eq!(store.fields_mut(EdictNumber::new(LIMIT_MAX_EDICTS)), None);
}

// spec EDICT-6.2: alloc fails with NoFreeEdicts when num_edicts is already LIMIT_MAX_EDICTS
// and every scanned edict was freed too recently to reuse; pins the no-free-edicts path and
// its message.
#[test]
fn alloc_no_free_edicts_message() {
    let mut store = store(0);
    // Grow num_edicts to LIMIT_MAX_EDICTS, freeing nothing, so none can be reused.
    while store.num_edicts() < LIMIT_MAX_EDICTS {
        _ = store.alloc(1.0).unwrap().number();
    }
    let err = store.alloc(1.0).unwrap_err();
    assert_eq!(err, EdictError::NoFreeEdicts);
}

// spec EDICT-5.1: maxclients reports the client-slot count the store was built with, not a
// constant; a store with 5 client slots reports 5.
#[test]
fn maxclients_reports_the_count() {
    let five = store(5);
    assert_eq!(five.maxclients(), 5);
    assert_eq!(five.num_edicts(), 6); // maxclients + 1
    let zero = store(0);
    assert_eq!(zero.maxclients(), 0);
}

// spec EDICT-1.7: edict_num accepts edict 0 (the world) and edict 1, and rejects a negative
// number; pins the lower bound `number < 0` (edict 0 must not be rejected).
#[test]
fn edict_num_accepts_world_and_first() {
    let s = store(1);
    assert_eq!(s.edict_num(0).unwrap(), EntityRef::from_bits(0));
    let size = s.layout().edict_size();
    assert_eq!(s.edict_num(1).unwrap(), EntityRef::from_bits(size));
    assert_eq!(
        s.edict_num(-1).unwrap_err(),
        EdictError::BadNumber { number: -1 }
    );
}

// spec EDICT-1.4: edicts are numbered from 0, the world; an `int` number converts both ways,
// a negative one names no edict, and one past `i32::MAX` has no `int` form.
#[test]
fn edict_number_converts_to_and_from_int() {
    assert_eq!(EdictNumber::WORLD, EdictNumber::new(0));
    assert_eq!(EdictNumber::from_i32(0), Some(EdictNumber::WORLD));
    assert_eq!(
        EdictNumber::from_i32(599).map(EdictNumber::index),
        Some(599)
    );
    assert_eq!(EdictNumber::from_i32(-1), None);
    assert_eq!(EdictNumber::from_i32(i32::MIN), None);
    assert_eq!(EdictNumber::new(599).to_i32(), Some(599));
    let max = usize::try_from(i32::MAX).unwrap();
    assert_eq!(EdictNumber::new(max).to_i32(), Some(i32::MAX));
    assert_eq!(EdictNumber::new(max + 1).to_i32(), None);
    assert_eq!(EdictNumber::new(42).to_string(), "42");
}

// ---- Copies ----

/// Whether two stores agree in everything the store models: the layout, the counts and every
/// edict's free flag, `freetime` and fields.
fn same_store(a: &EdictStore, b: &EdictStore) -> bool {
    a.layout() == b.layout()
        && a.num_edicts() == b.num_edicts()
        && a.maxclients() == b.maxclients()
        && (0..LIMIT_MAX_EDICTS).all(|n| {
            let n = EdictNumber::new(n);
            a.is_free(n) == b.is_free(n)
                && a.freetime(n).map(f32::to_bits) == b.freetime(n).map(f32::to_bits)
                && a.fields(n) == b.fields(n)
        })
}

// No spec statement: the differential restores a store from a snapshot with `clone_from`
// (DIFF-12.2), which must leave the copy equal to the snapshot whatever was done to it since.
#[test]
fn clone_from_restores_a_changed_copy() {
    let mut snapshot = store(1);
    let spawned = snapshot.alloc(1.0).unwrap().number();
    snapshot.set_field(spawned, 7, Slot::from_f32(3.5)).unwrap();
    let mut copy = snapshot.clone();
    assert!(same_store(&copy, &snapshot));

    let other = copy.alloc(2.0).unwrap().number();
    copy.set_field(other, 9, Slot::from_i32(-4)).unwrap();
    copy.set_field(EdictNumber::new(0), 1, Slot::from_i32(11))
        .unwrap();
    copy.free(spawned, 2.5);
    assert!(!same_store(&copy, &snapshot));

    copy.clone_from(&snapshot);
    assert!(same_store(&copy, &snapshot));
}

// No spec statement: `restore_from` leaves a copy equal to its snapshot after each way an
// edict is written (a field set, the slots taken for writing, a clear, an allocation, a
// free), again on a second restore, and when the copy was the one cloned from.
#[test]
fn restore_from_undoes_every_kind_of_write() {
    let mut copy = store(1);
    let kept = copy.alloc(1.0).unwrap().number();
    copy.set_field(kept, 7, Slot::from_f32(3.5)).unwrap();
    let snapshot = copy.clone();
    for round in 0..2 {
        copy.set_field(EdictNumber::new(0), 1, Slot::from_i32(11))
            .unwrap();
        copy.set_field(EdictNumber::new(500), 2, Slot::from_i32(round))
            .unwrap();
        if let Some(slot) = copy
            .fields_mut(EdictNumber::new(400))
            .and_then(|f| f.first_mut())
        {
            *slot = Slot::from_i32(9);
        }
        copy.clear_edict(EdictNumber::new(300));
        let spawned = copy.alloc(2.0).unwrap().number();
        copy.set_field(spawned, 9, Slot::from_i32(-4)).unwrap();
        copy.free(kept, 2.5);
        copy.free(EdictNumber::new(200), 3.5);
        assert!(!same_store(&copy, &snapshot));
        copy.restore_from(&snapshot);
        assert!(same_store(&copy, &snapshot));
    }
}

// No spec statement: the first `restore_from` copies every edict, whatever the two stores were
// before, a new store and a clone included.
#[test]
fn the_first_restore_copies_every_edict() {
    let mut written = store(1);
    written
        .set_field(EdictNumber::new(3), 0, Slot::from_i32(8))
        .unwrap();
    let mut fresh = store(1);
    fresh.restore_from(&written);
    assert!(same_store(&fresh, &written));

    let other = store(1);
    let mut cloned = other.clone();
    cloned.restore_from(&written);
    assert!(!same_store(&other, &written));
    assert!(same_store(&cloned, &written));
}

// No spec statement: `restore_from` a store of another layout copies it whole.
#[test]
fn restore_from_takes_another_layout() {
    let mut wide = EdictStore::new(
        EdictLayout::new(200, GLOBALS_128, Definitions::Quake).unwrap(),
        4,
    )
    .unwrap();
    wide.set_field(EdictNumber::new(3), 150, Slot::from_i32(8))
        .unwrap();
    let mut narrow = store(1);
    narrow.restore_from(&wide);
    assert!(same_store(&narrow, &wide));
}

// No spec statement: `clone_from` from a store of another layout and client count takes that
// layout, its field count included.
#[test]
fn clone_from_takes_another_layout() {
    let mut wide = EdictStore::new(
        EdictLayout::new(200, GLOBALS_128, Definitions::Quake).unwrap(),
        4,
    )
    .unwrap();
    wide.set_field(EdictNumber::new(3), 150, Slot::from_i32(8))
        .unwrap();
    let mut narrow = store(1);
    narrow.clone_from(&wide);
    assert!(same_store(&narrow, &wide));
    assert_eq!(
        narrow.field(EdictNumber::new(3), 150),
        Some(Slot::from_i32(8))
    );
}

// The preview host's record of what happened to the edicts (BRIDGE-3.1): nothing until
// tracking starts, then every allocation, free and write in order, a write of the same value
// included and a second free of a free edict not; taking empties it and stopping drops it.
#[test]
fn tracking_records_allocations_frees_and_writes() {
    let mut store = store(1);
    let n = store.alloc(0.0).unwrap().number();
    store.set_field(n, 3, Slot::from_f32(1.0)).unwrap();
    assert!(store.take_events().is_empty());

    store.track(Tracking::On);
    let m = store.alloc(0.0).unwrap().number();
    store.set_field(m, 3, Slot::from_f32(1.0)).unwrap();
    store.set_field(m, 3, Slot::from_f32(1.0)).unwrap();
    assert!(store.set_field(m, usize::MAX, Slot::ZERO).is_err());
    store.free(n, 1.0);
    store.free(n, 1.0);
    store.free(EdictNumber::new(LIMIT_MAX_EDICTS), 1.0);
    assert_eq!(
        store.take_events(),
        [
            EdictEvent::Allocated(m),
            EdictEvent::Written(m, 3),
            EdictEvent::Written(m, 3),
            EdictEvent::Freed(n),
        ]
    );
    assert!(store.take_events().is_empty());

    store.set_field(m, 4, Slot::ZERO).unwrap();
    let mut copy = store.clone();
    assert_eq!(copy.take_events(), [EdictEvent::Written(m, 4)]);
    let mut into = self::store(1);
    into.clone_from(&store);
    assert_eq!(into.take_events(), [EdictEvent::Written(m, 4)]);
    store.track(Tracking::Off);
    assert!(store.take_events().is_empty());
}

// spec WORLD-10.1: a store given another layout keeps num_edicts, the client slots and each
// edict's free flag and freetime, with every field slot of the new layout zero
#[test]
fn a_store_with_another_layout_keeps_its_edicts() {
    let mut old = store(1);
    let a = old.alloc(5.0).unwrap().number();
    let b = old.alloc(5.0).unwrap().number();
    old.set_field(a, 0, Slot::from_f32(1.0)).unwrap();
    old.free(b, 7.0);
    let wider = EdictLayout::new(FIELDS_105 + 3, GLOBALS_128, Definitions::Quake).unwrap();
    let new = old.with_layout(wider).unwrap();
    assert_eq!(new.num_edicts(), old.num_edicts());
    assert_eq!(new.maxclients(), 1);
    assert_eq!(new.is_free(a), Some(false));
    assert_eq!(new.is_free(b), Some(true));
    assert_eq!(new.freetime(b), Some(7.0));
    assert_eq!(new.fields(a).unwrap().len(), FIELDS_105 + 3);
    assert!(new.fields(a).unwrap().iter().all(|s| *s == Slot::ZERO));
}

// spec EDICT-1.10: a store made with more edicts allocates, names and numbers up to that many,
// and fails past it; a capacity below id's 600 is taken as 600
#[test]
fn a_store_with_more_edicts() {
    let capacity = crate::EdictCapacity::at_least_ids(700);
    assert_eq!(capacity.get(), 700);
    assert_eq!(
        crate::EdictCapacity::at_least_ids(10),
        crate::EdictCapacity::ID
    );
    assert_eq!(crate::EdictCapacity::default().get(), LIMIT_MAX_EDICTS);
    let mut store = EdictStore::with_capacity(layout_105(), 1, capacity).unwrap();
    assert_eq!(store.capacity(), capacity);
    while store.num_edicts() < 700 {
        _ = store.alloc(1.0).unwrap().number();
    }
    assert_eq!(store.alloc(1.0).unwrap_err(), EdictError::NoFreeEdicts);
    let size = layout_105().edict_size();
    // EDICT-1.9 and EDICT-1.7 name the array's size.
    assert_eq!(
        store.edict_number(EntityRef::from_bits(699 * size)),
        Some(EdictNumber::new(699))
    );
    assert_eq!(store.edict_number(EntityRef::from_bits(700 * size)), None);
    assert!(store.edict_num(699).is_ok());
    assert!(store.edict_num(700).is_err());
    assert_eq!(
        store.num_for_edict(EntityRef::from_bits(650 * size)),
        Ok(EdictNumber::new(650))
    );
    // An edict never written reads as zeroes of every field, and one written keeps the write.
    let mut grown = EdictStore::new(layout_105(), 1).unwrap();
    grown.grow(capacity);
    assert_eq!(grown.capacity(), capacity);
    grown.grow(crate::EdictCapacity::ID);
    assert_eq!(grown.capacity(), capacity, "an array never shrinks");
    let last = EdictNumber::new(699);
    assert_eq!(grown.fields(last).unwrap(), [Slot::ZERO; FIELDS_105]);
    assert_eq!(grown.field(last, FIELDS_105 - 1), Some(Slot::ZERO));
    assert_eq!(grown.field(last, FIELDS_105), None);
    grown.set_field(last, 3, Slot::from_f32(2.0)).unwrap();
    let copy = grown.clone();
    assert_eq!(copy.field(last, 3), Some(Slot::from_f32(2.0)));
    assert_eq!(copy.fields(last).unwrap().len(), FIELDS_105);
    assert_eq!(
        copy.fields(EdictNumber::new(698)).unwrap().len(),
        FIELDS_105
    );
    // The default store keeps id's 600.
    let ids = EdictStore::new(layout_105(), 1).unwrap();
    assert_eq!(ids.capacity(), crate::EdictCapacity::ID);
    assert!(ids.edict_num(600).is_err());
}

/// The rows of `table` but those named in `without`, each later row moved down by the slots the
/// removed rows took, with `with` put in after the row named in its first item: the table a
/// game's `progdefs.h` gives when it removes and adds names to another's.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the slots are below 200, so the sums cannot wrap"
)]
fn edited(table: &[SysVar], without: &[&str], with: (&str, SysVar)) -> Vec<SysVar> {
    let mut out = Vec::new();
    let mut shift = 0_usize;
    for var in table {
        if without.contains(&var.name) {
            shift += var.etype.slot_count();
            continue;
        }
        out.push(SysVar {
            slot: var.slot - shift
                + if out.iter().any(|v: &SysVar| v.name == with.1.name) {
                    with.1.etype.slot_count()
                } else {
                    0
                },
            ..*var
        });
        if var.name == with.0 {
            out.push(with.1);
        }
    }
    out
}

// spec QW-1.3: QuakeWorld's system globals are Quake's less deathmatch, coop and teamplay, with
// the entity newmis after frametime, slots 28 to 89
#[test]
fn quake_world_globals_edit_quakes() {
    let newmis = SysVar {
        name: "newmis",
        slot: 33,
        etype: Etype::Entity,
    };
    assert_eq!(
        QW_SYSTEM_GLOBALS,
        edited(
            SYSTEM_GLOBALS,
            &["deathmatch", "coop", "teamplay"],
            ("frametime", newmis)
        )
    );
    let last = QW_SYSTEM_GLOBALS.last().unwrap();
    assert_eq!((last.name, last.slot), ("SetChangeParms", 89));
    assert_eq!(QW_SYSTEM_GLOBALS.len(), QwSysGlobal::ALL.len());
    assert_eq!(QwSysGlobal::Newmis.slot(), 33);
    assert_eq!(QwSysGlobal::SelfEntity.ofs(), SysGlobal::SelfEntity.ofs());
}

// spec QW-1.4: QuakeWorld's system fields are Quake's less punchangle and idealpitch, with the
// float lastruntime after ltime, slots 0 to 101
#[test]
fn quake_world_fields_edit_quakes() {
    let lastruntime = SysVar {
        name: "lastruntime",
        slot: 8,
        etype: Etype::Float,
    };
    assert_eq!(
        QW_SYSTEM_FIELDS,
        edited(
            SYSTEM_FIELDS,
            &["punchangle", "idealpitch"],
            ("ltime", lastruntime)
        )
    );
    let last = QW_SYSTEM_FIELDS.last().unwrap();
    assert_eq!((last.name, last.slot + 1), ("noise3", 102));
    assert_eq!(QwSysField::Lastruntime.slot(), 8);
    assert_eq!(QwSysField::Noise3.name(), SysField::Noise3.name());
}

// spec QW-1.3, QW-1.4: each game's definitions are found by its header CRC's game, and look up
// by name and slot in that game's tables only
#[test]
fn each_game_has_its_own_system_definitions() {
    let quake = SystemDefs::of(Definitions::Quake);
    let qw = SystemDefs::of(Definitions::QuakeWorld);
    assert_eq!((quake, qw), (SystemDefs::QUAKE, SystemDefs::QUAKE_WORLD));
    assert_eq!(qw.globals(), QW_SYSTEM_GLOBALS);
    assert_eq!(qw.fields(), QW_SYSTEM_FIELDS);
    assert!(quake.global_by_name("newmis").is_none());
    assert_eq!(qw.global_by_name("newmis").unwrap().slot, 33);
    assert!(qw.global_by_name("deathmatch").is_none());
    assert_eq!(qw.field_by_name("lastruntime").unwrap().slot, 8);
    assert!(qw.field_by_name("punchangle").is_none());
    assert_eq!(qw.global_at_slot(35).unwrap().name, "mapname");
    assert_eq!(quake.global_at_slot(35).unwrap().name, "deathmatch");
    assert_eq!(qw.field_at_slot(9).unwrap().name, "movetype");
    let source = qw.defs_source();
    assert!(source.starts_with("entity self;\nentity other;\n"));
    assert!(source.contains("entity newmis;\n"));
    assert!(source.contains(".float lastruntime;\n"));
    assert!(source.ends_with(".string noise3;\nvoid end_sys_fields;\n"));
    assert!(!source.contains("deathmatch"));
}

// spec QW-1.3, QW-1.4: a layout is checked against its game's system definitions: QuakeWorld's
// end at global 90 and field 102, so a program with no fields of its own loads, and one short
// of them is refused with QuakeWorld's bound
#[test]
fn a_layout_is_checked_against_its_games_definitions() {
    let qw = SystemDefs::QUAKE_WORLD;
    assert_eq!((qw.globals_end(), qw.fields_end()), (90, 102));
    assert_eq!(
        (
            SystemDefs::QUAKE.globals_end(),
            SystemDefs::QUAKE.fields_end()
        ),
        (EDICT_SYS_GLOBALS_END, EDICT_SYS_FIELDS_END)
    );
    assert!(EdictLayout::new(102, 90, Definitions::QuakeWorld).is_ok());
    assert_eq!(
        EdictLayout::new(101, 90, Definitions::QuakeWorld),
        Err(LayoutError::FieldsTooFew {
            fields: 101,
            needed: 102
        })
    );
    assert_eq!(
        EdictLayout::new(102, 89, Definitions::QuakeWorld),
        Err(LayoutError::GlobalsTooFew {
            globals: 89,
            needed: 90
        })
    );
    assert_eq!(
        EdictLayout::new(102, 128, Definitions::Quake),
        Err(LayoutError::FieldsTooFew {
            fields: 102,
            needed: 105
        })
    );
}

// ---- QW-1.5, QW-2: QuakeWorld's system slots and edict array ----

/// QuakeWorld's layout with no fields or globals of its own.
fn qw_layout() -> EdictLayout {
    let qw = SystemDefs::QUAKE_WORLD;
    EdictLayout::new(qw.fields_end(), qw.globals_end(), Definitions::QuakeWorld).unwrap()
}

// spec QW-1.5: a Quake-named system variable resolves to the slot of the same name in the
// game's own definitions; Quake's are its own, and a name the game lacks has none
#[test]
fn system_variables_resolve_by_name_in_each_game() {
    for field in SysField::ALL {
        assert_eq!(SystemDefs::QUAKE.field_slot(*field), Some(field.slot()));
    }
    for global in SysGlobal::ALL {
        assert_eq!(SystemDefs::QUAKE.global_slot(*global), Some(global.slot()));
    }
    let qw = SystemDefs::QUAKE_WORLD;
    for field in SysField::ALL {
        let named = qw.field_by_name(field.name()).map(|var| var.slot);
        assert_eq!(qw.field_slot(*field), named, "{}", field.name());
    }
    for global in SysGlobal::ALL {
        let named = qw.global_by_name(global.name()).map(|var| var.slot);
        assert_eq!(qw.global_slot(*global), named, "{}", global.name());
    }
    assert_eq!(qw.field_slot(SysField::Frame), Some(28));
    assert_eq!(qw.field_slot(SysField::Nextthink), Some(44));
    assert_eq!(qw.field_slot(SysField::Punchangle), None);
    assert_eq!(qw.field_slot(SysField::Idealpitch), None);
    assert_eq!(qw.global_slot(SysGlobal::SelfEntity), Some(28));
    assert_eq!(qw.global_slot(SysGlobal::Serverflags), Some(36));
    for gone in [SysGlobal::Deathmatch, SysGlobal::Coop, SysGlobal::Teamplay] {
        assert_eq!(qw.global_slot(gone), None);
    }
}

// spec QW-1.5, EDICT-7.1: ED_Free clears each field at the slot of its name in the progs' game:
// QuakeWorld's model, frame and nextthink, not Quake's slots of those names
#[test]
fn free_clears_quake_world_fields_at_their_slots() {
    let mut store = EdictStore::new(qw_layout(), 0).unwrap();
    let number = store.alloc(5.0).unwrap().number();
    for slot in 0..SystemDefs::QUAKE_WORLD.fields_end() {
        store.set_field(number, slot, Slot::from_f32(7.0)).unwrap();
    }
    store.free(number, 6.0);
    let at = |slot| store.field(number, slot).unwrap().as_f32();
    // QuakeWorld's model 27, frame 28 and origin 11 to 13 are cleared; nextthink 44 is -1.
    for slot in [27, 28, 11, 12, 13] {
        assert_eq!(at(slot), 0.0, "slot {slot}");
    }
    assert_eq!(at(44).to_bits(), EDICT_FREED_NEXTTHINK.to_bits());
    // Quake's frame 30 and nextthink 46 are other fields in QuakeWorld (effects at 30), kept.
    assert_eq!(at(30), 7.0);
    assert_eq!(at(46), 7.0);
}

// spec QW-2.1: QuakeWorld's array has 768 edicts and always all 32 client slots, so map edicts
// start at 33 whatever maxclients is; more than 32 is refused
#[test]
fn quake_world_has_768_edicts_and_32_client_slots() {
    let capacity = crate::EdictCapacity::of(Game::QuakeWorld);
    assert_eq!(capacity.get(), 768);
    assert_eq!(
        crate::EdictCapacity::of(Game::Quake),
        crate::EdictCapacity::ID
    );
    let mut store = EdictStore::with_capacity(qw_layout(), 8, capacity).unwrap();
    assert_eq!(store.num_edicts(), 33);
    assert_eq!(store.alloc(1.0), Ok(Allocation::Free(EdictNumber::new(33))));
    assert_eq!(
        EdictStore::new(qw_layout(), 33).unwrap_err(),
        EdictError::BadMaxclients {
            maxclients: 33,
            most: 32
        }
    );
    assert!(EdictStore::new(qw_layout(), 32).is_ok());
}

// spec QW-2.2: a full QuakeWorld array with nothing free steps on its last edict, clearing it
// and leaving num_edicts as it is, where Quake's fails with no free edicts
#[test]
fn a_full_quake_world_array_steps_on_its_last_edict() {
    let capacity = crate::EdictCapacity::of(Game::QuakeWorld);
    let mut store = EdictStore::with_capacity(qw_layout(), 0, capacity).unwrap();
    while store.num_edicts() < capacity.get() {
        _ = store.alloc(1.0).unwrap();
    }
    let last = EdictNumber::new(767);
    store.set_field(last, 0, Slot::from_f32(3.0)).unwrap();
    assert_eq!(store.alloc(1.0), Ok(Allocation::SteppedOn(last)));
    assert_eq!(store.num_edicts(), 768);
    assert_eq!(store.field(last, 0), Some(Slot::ZERO));
    assert_eq!(store.is_free(last), Some(false));

    let mut quake = EdictStore::new(layout_105(), 0).unwrap();
    while quake.num_edicts() < LIMIT_MAX_EDICTS {
        _ = quake.alloc(1.0).unwrap();
    }
    assert_eq!(quake.alloc(1.0), Err(EdictError::NoFreeEdicts));
}

// spec QW-2.3: EDICT-3.5's bound over QuakeWorld's 768 edicts is 699026 field slots
#[test]
fn quake_world_field_bound_is_over_768_edicts() {
    assert_eq!(QW_EDICT_MAX_FIELDS, 699_026);
    let globals = SystemDefs::QUAKE_WORLD.globals_end();
    assert!(EdictLayout::new(QW_EDICT_MAX_FIELDS, globals, Definitions::QuakeWorld).is_ok());
    assert_eq!(
        EdictLayout::new(QW_EDICT_MAX_FIELDS + 1, globals, Definitions::QuakeWorld),
        Err(LayoutError::FieldsTooMany {
            fields: QW_EDICT_MAX_FIELDS + 1,
            most: QW_EDICT_MAX_FIELDS
        })
    );
}

// spec QW-2.1: QuakeWorld keeps the requested maxclients as svs.maxclients while its client
// edicts are 1 to 32, and a store made with fewer than 768 edicts takes 768
#[test]
fn quake_world_keeps_maxclients_beside_its_32_client_slots() {
    let store = EdictStore::with_capacity(qw_layout(), 8, crate::EdictCapacity::ID).unwrap();
    assert_eq!(store.maxclients(), 8);
    assert_eq!(store.client_slots(), 32);
    assert_eq!(store.capacity().get(), 768);
    assert!(store.is_client(EdictNumber::new(32)));
    assert!(!store.is_client(EdictNumber::new(33)));
    let quake = EdictStore::new(layout_105(), 8).unwrap();
    assert_eq!(quake.client_slots(), 8);
    assert!(!quake.is_client(EdictNumber::new(9)));
}

// spec QW-2.2, EDICT-1.10: the edict stepped on is the last of the array, whose size a larger
// capacity names
#[test]
fn the_edict_stepped_on_is_the_arrays_last() {
    let capacity = crate::EdictCapacity::at_least_ids(800);
    let mut store = EdictStore::with_capacity(qw_layout(), 0, capacity).unwrap();
    while store.num_edicts() < 800 {
        _ = store.alloc(1.0).unwrap();
    }
    assert_eq!(
        store.alloc(1.0),
        Ok(Allocation::SteppedOn(EdictNumber::new(799)))
    );
}

// spec QW-2.4: a store is carried to a new layout of its own game only; another game's is
// refused
#[test]
fn a_store_keeps_its_game_across_a_reload() {
    let quake = EdictStore::new(layout_105(), 1).unwrap();
    assert_eq!(
        quake.with_layout(qw_layout()).map(drop),
        Err(EdictError::GameChanged {
            from: Game::Quake,
            to: Game::QuakeWorld
        })
    );
    assert_eq!(
        EdictError::GameChanged {
            from: Game::Quake,
            to: Game::QuakeWorld
        }
        .to_string(),
        "the progs is for QuakeWorld, not Quake: load the map again"
    );
    let qw = EdictStore::new(qw_layout(), 1).unwrap();
    assert!(qw.with_layout(qw_layout()).is_ok());
}

// ---- H2-1.3, H2-1.4, H2-2.1: Hexen II's system definitions and edict array ----

/// The slot of global `name` in `defs`, if it has one.
fn global_slot(defs: SystemDefs, name: &str) -> Option<usize> {
    defs.global_by_name(name).map(|var| var.slot)
}

// spec H2-1.3: each version's globals from slot 28: 1.03 has no `randomclass`, only 1.12 has
// `cl_playerclass` and it lacks `modelindex_assassin` to `modelindex_necromancer`; `parm3` is a
// string after `parm16`, and the entry points end with `ClassChangeWeapon`
#[test]
fn hexen2_system_globals_per_version() {
    let v103 = SystemDefs::of(Definitions::Hexen2V103);
    let v111 = SystemDefs::of(Definitions::Hexen2V111);
    let v112 = SystemDefs::of(Definitions::Hexen2V112);
    assert_eq!(
        (v103, v111, v112),
        (
            SystemDefs::HEXEN2_V103,
            SystemDefs::HEXEN2_V111,
            SystemDefs::HEXEN2_V112
        )
    );
    assert_eq!(
        [
            H2_V103_SYSTEM_GLOBALS.len(),
            H2_V111_SYSTEM_GLOBALS.len(),
            H2_V112_SYSTEM_GLOBALS.len()
        ],
        [66, 67, 64]
    );
    let slots = |name| [v103, v111, v112].map(|defs| global_slot(defs, name));
    assert_eq!(slots("self"), [Some(28); 3]);
    assert_eq!(slots("deathmatch"), [Some(36); 3]);
    assert_eq!(slots("randomclass"), [None, Some(37), Some(37)]);
    assert_eq!(slots("coop"), [Some(37), Some(38), Some(38)]);
    assert_eq!(slots("cl_playerclass"), [None, None, Some(40)]);
    assert_eq!(slots("serverflags"), [Some(39), Some(40), Some(41)]);
    assert_eq!(slots("crouch_cnt"), [Some(86), Some(87), Some(88)]);
    assert_eq!(slots("modelindex_assassin"), [Some(87), Some(88), None]);
    assert_eq!(slots("modelindex_necromancer"), [Some(90), Some(91), None]);
    assert_eq!(slots("modelindex_sheep"), [Some(91), Some(92), Some(89)]);
    assert_eq!(
        slots("ClassChangeWeapon"),
        [Some(103), Some(104), Some(101)]
    );
    assert_eq!(slots("SetNewParms"), [None; 3]);
    assert_eq!(
        slots("parm3").map(|slot| slot.map(|s| s - 15)),
        slots("parm1")
    );
    assert_eq!(
        slots("parm4").map(|slot| slot.map(|s| s - 2)),
        slots("parm1")
    );
    assert_eq!(v111.global_by_name("parm3").unwrap().etype, Etype::String);
    assert_eq!(v111.global_by_name("parm16").unwrap().etype, Etype::Float);
    assert_eq!(
        v111.global_by_name("msg_entity").unwrap().etype,
        Etype::Entity
    );
    assert_eq!(
        [v103, v111, v112].map(SystemDefs::globals_end),
        [104, 105, 102]
    );
    // QW-1.5's lookup by Quake's name finds each at this version's slot.
    assert_eq!(v103.global_slot(SysGlobal::Coop), Some(37));
    assert_eq!(v112.global_slot(SysGlobal::Coop), Some(38));
    assert_eq!(v111.global_slot(SysGlobal::Parm3), Some(62));
    assert_eq!(v111.global_slot(SysGlobal::Setnewparms), None);
    assert_eq!(H2V112SysGlobal::ClPlayerclass.slot(), 40);
    assert_eq!(H2V103SysGlobal::Coop.slot(), 37);
    assert_eq!(
        H2V111SysGlobal::ClassChangeWeapon.name(),
        "ClassChangeWeapon"
    );
    let source = v112.defs_source();
    assert!(source.contains("float cl_playerclass;\n"));
    assert!(source.contains("void() ClassChangeWeapon;\nvoid end_sys_globals;\n"));
}

// spec H2-1.4: the 138 system fields, slots 0 to 165, are the same in every version; a mod's own
// start at 166
#[test]
fn hexen2_system_fields() {
    let all = [
        Definitions::Hexen2V103,
        Definitions::Hexen2V111,
        Definitions::Hexen2V112,
    ]
    .map(SystemDefs::of);
    for defs in all {
        assert_eq!(defs.fields(), H2_SYSTEM_FIELDS);
        assert_eq!(defs.fields_end(), 166);
    }
    assert_eq!(H2_SYSTEM_FIELDS.len(), 138);
    let h2 = SystemDefs::HEXEN2_V111;
    let field = |name| h2.field_by_name(name).map(|var| (var.slot, var.etype));
    assert_eq!(field("punchangle"), Some((25, Etype::Vector)));
    assert_eq!(field("classname"), Some((28, Etype::String)));
    assert_eq!(field("playerclass"), Some((59, Etype::Float)));
    assert_eq!(field("movedir"), Some((130, Etype::Vector)));
    assert_eq!(field("message"), Some((133, Etype::Float)));
    assert_eq!(field("cameramode"), Some((162, Etype::Entity)));
    assert_eq!(field("chainmoved"), Some((164, Etype::Function)));
    assert_eq!(field("string_index"), Some((165, Etype::Float)));
    assert_eq!(field("ammo_shells"), None);
    assert_eq!(h2.field_slot(SysField::Message), Some(133));
    assert_eq!(h2.field_slot(SysField::Nextthink), Some(50));
    assert_eq!(h2.field_slot(SysField::AmmoShells), None);
    assert_eq!(H2SysField::StringIndex.slot(), 165);
    assert!(
        h2.defs_source()
            .ends_with(".float string_index;\nvoid end_sys_fields;\n")
    );
    let layout = EdictLayout::new(166, 105, Definitions::Hexen2V111).unwrap();
    assert_eq!(layout.game(), Game::Hexen2);
    assert_eq!(layout.definitions(), Definitions::Hexen2V111);
    assert_eq!(layout.system_defs(), h2);
    assert_eq!(
        EdictLayout::new(165, 105, Definitions::Hexen2V111),
        Err(LayoutError::FieldsTooFew {
            fields: 165,
            needed: 166
        })
    );
    assert_eq!(
        EdictLayout::new(166, 101, Definitions::Hexen2V112),
        Err(LayoutError::GlobalsTooFew {
            globals: 101,
            needed: 102
        })
    );
    assert!(EdictLayout::new(EDICT_MAX_FIELDS, 105, Definitions::Hexen2V111).is_ok());
    assert!(EdictLayout::new(EDICT_MAX_FIELDS + 1, 105, Definitions::Hexen2V111).is_err());
}

// spec H2-2.1: Hexen II's array holds 600 edicts, its search for a free edict starts past
// the temporary edicts, and full with none free, alloc fails as Quake's does
#[test]
fn hexen2_alloc_fails_at_600() {
    let layout = EdictLayout::new(166, 105, Definitions::Hexen2V111).unwrap();
    let mut store = EdictStore::new(layout, 1).unwrap();
    assert_eq!(store.num_edicts(), 2 + H2_MAX_TEMP_EDICTS);
    let first = store.alloc(10.0).unwrap().number();
    assert_eq!(first.index(), 2 + H2_MAX_TEMP_EDICTS);
    store.free(first, 10.0);
    // A temporary edict is free and old enough, but spawn never looks at one.
    assert_eq!(
        store.alloc(10.0).unwrap().number().index(),
        3 + H2_MAX_TEMP_EDICTS
    );
    while store.num_edicts() < 600 {
        _ = store.alloc(10.0).expect("spawn below 600");
    }
    assert_eq!(store.alloc(10.0), Err(EdictError::NoFreeEdicts));
}

// spec H2-5.1: a Hexen II map starts with 30 temporary edicts after the clients, each free
// with a freetime of -999; Quake's starts with none
#[test]
fn hexen2_temporary_edicts_start_free() {
    let layout = EdictLayout::new(166, 105, Definitions::Hexen2V111).unwrap();
    let store = EdictStore::new(layout, 2).unwrap();
    assert_eq!(H2_MAX_TEMP_EDICTS, 30);
    assert_eq!(store.num_edicts(), 3 + 30);
    for n in 0..store.num_edicts() {
        let number = EdictNumber::new(n);
        let temporary = (3..33).contains(&n);
        assert_eq!(store.is_free(number), Some(temporary), "{n}");
        let freetime = if temporary { -999.0 } else { 0.0 };
        assert_eq!(store.freetime(number), Some(freetime), "{n}");
    }
    assert_eq!(store.is_free(EdictNumber::new(33)), Some(false));
    let quake = EdictStore::new(layout_105(), 2).unwrap();
    assert_eq!(quake.num_edicts(), 3);
}

// spec H2-5.2: alloc_temp takes the first reusable temporary edict, else steps on the one
// taken longest ago, the first of equals; alloctime is the clock, -1 once freed
#[test]
fn hexen2_alloc_temp() {
    let layout = EdictLayout::new(166, 105, Definitions::Hexen2V111).unwrap();
    let mut store = EdictStore::new(layout, 1).unwrap();
    let taken: Vec<usize> = (0..30)
        .map(|n| store.alloc_temp(f64::from(n) + 5.0).unwrap().index())
        .collect();
    assert_eq!(taken, (2..32).collect::<Vec<_>>());
    assert_eq!(store.alloctime(EdictNumber::new(2)), Some(5.0));
    // None free: the least alloctime, edict 2, is stepped on.
    assert_eq!(store.alloc_temp(40.0).unwrap().index(), 2);
    assert_eq!(store.alloctime(EdictNumber::new(2)), Some(40.0));
    assert_eq!(store.alloc_temp(41.0).unwrap().index(), 3);
    // ED_Free sets alloctime to -1, so a freed edict no one may reuse yet is the least.
    store.free(EdictNumber::new(10), 50.0);
    assert_eq!(store.alloctime(EdictNumber::new(10)), Some(-1.0));
    assert_eq!(store.alloc_temp(50.25).unwrap().index(), 10);
    assert!(format!("{store:?}").contains("alloctime: 50.25"));
    // Of two freed edicts, the first that may be reused is taken, not the first freed: one
    // freed before 2 seconds, or more than half a second ago.
    let reuse = |freed: [(usize, f64); 2], now: f64| {
        let mut store = EdictStore::new(layout, 1).unwrap();
        for n in 0..30 {
            _ = store.alloc_temp(f64::from(n)).unwrap();
        }
        for (number, at) in freed {
            store.free(EdictNumber::new(number), at);
        }
        store.alloc_temp(now).unwrap().index()
    };
    assert_eq!(reuse([(8, 2.0), (10, 1.5)], 2.0), 10);
    assert_eq!(reuse([(8, 10.0), (10, 9.0)], 10.25), 10);
    assert_eq!(reuse([(8, 10.0), (10, 9.0)], 10.5), 10);
    assert_eq!(reuse([(8, 10.0), (10, 9.0)], 10.75), 8);
    // Equal alloctimes: the first is taken.
    let mut even = EdictStore::new(layout, 1).unwrap();
    for _ in 0..30 {
        _ = even.alloc_temp(5.0).unwrap();
    }
    assert_eq!(even.alloc_temp(5.0).unwrap().index(), 2);
    // Stepped on at the same time, edict 2 is still the first of equals.
    assert_eq!(even.alloc_temp(5.0).unwrap().index(), 2);
    // Taken at 6, it is no longer least: edict 3 is.
    assert_eq!(even.alloc_temp(6.0).unwrap().index(), 2);
    assert_eq!(even.alloc_temp(7.0).unwrap().index(), 3);
    let mut quake = EdictStore::new(layout_105(), 1).unwrap();
    assert_eq!(quake.alloc_temp(5.0), None);
}

// ---- FTEVM: the layout FTE's virtual machine uses ----

/// Quake on FTEQW.
fn fteqw() -> GameProfile {
    GameProfile::new(Game::Quake, Engine::Fteqw).unwrap()
}

/// A program of Quake's whose entities have [`FIELDS_105`] fields.
fn program_105() -> Vec<u8> {
    qc_progs::write(&qc_progs::ProgsFile {
        entityfields: i32::try_from(FIELDS_105).unwrap(),
        global_defs: vec![qc_progs::Def::default()],
        field_defs: vec![qc_progs::Def::default()],
        functions: vec![qc_progs::Function::default()],
        statements: vec![qc_progs::Statement::default()],
        strings: vec![0],
        globals: vec![Slot::ZERO; GLOBALS_128],
        ..qc_progs::ProgsFile::default()
    })
    .unwrap()
}

// spec ENGT-3.16: a program is not run as another game than the one it was built for
#[test]
fn a_program_is_not_run_as_another_game() {
    let bytes = program_105();
    let progs = qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    let error = EdictLayout::for_profile(&progs, GameProfile::own(Game::Hexen2)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "progs.dat is a program for Quake, not for Hexen II"
    );
}

/// The layout FTE's opcodes use for a program whose entities have [`FIELDS_105`] fields.
fn fte_layout() -> EdictLayout {
    let bytes = program_105();
    let progs = qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    EdictLayout::for_profile(&progs, fteqw()).unwrap()
}

// spec FTEVM-2.7: an entity value is the entity's number
// spec FTEVM-2.4: a pointer to a field is its address, and only a field's address is one
#[test]
fn fte_numbers_entities_and_addresses_fields() {
    let layout = fte_layout();
    assert_eq!(layout.profile(), fteqw());
    assert_eq!(layout_105().profile(), GameProfile::default());
    assert_eq!(layout_105().fte_memory(), None);
    let three = EdictNumber::new(3);
    assert_eq!(layout.entity_value(three), Some(EntityRef::from_bits(3)));
    assert_eq!(layout.multiple_of_edict(EntityRef::from_bits(3)), Some(3));
    assert_eq!(layout.multiple_of_edict(EntityRef::from_bits(-1)), None);

    let memory = *layout.fte_memory().unwrap();
    let address = i32::try_from(memory.fields(three).unwrap()).unwrap();
    let pointer = layout.pointer_value(three, 46).unwrap();
    assert_eq!(pointer, PointerRef::from_bits(address + 4 * 46));
    assert_eq!(layout.pointer_slot(pointer), Some((three, 46)));
    assert_eq!(layout.pointer_value(three, FIELDS_105), None);
    assert_eq!(layout.pointer_value(EdictNumber::new(usize::MAX), 0), None);
    let global = i32::try_from(memory.globals()).unwrap();
    for other in [address + 1, address - 4, global, 0, -1] {
        assert_eq!(
            layout.pointer_slot(PointerRef::from_bits(other)),
            None,
            "{other}"
        );
    }
}

// ---- FTEVM-24: the fields of an added program ----

// spec FTEVM-24.4: every entity gets the fields that a program adds, and keeps the values it has
#[test]
fn entities_get_the_fields_of_an_added_program() {
    let mut store = fte_store(2);
    let first = EdictNumber::new(1);
    store.set_field(first, 1, Slot::from_i32(7)).unwrap();
    assert_eq!(store.field(first, FIELDS_105), None);
    store.add_fields(FIELDS_105 + 1).unwrap();
    assert_eq!(store.field(first, 1), Some(Slot::from_i32(7)));
    assert_eq!(store.field(first, FIELDS_105), Some(Slot::ZERO));
    let next = store.alloc_fteqw(0.0).unwrap();
    assert_eq!(store.field(next, FIELDS_105), Some(Slot::ZERO));
    assert_eq!(store.layout().profile(), fteqw());
    assert!(store.layout().fte_memory().is_some());
}

// ---- FTEBI-15: how FTE takes an entity ----

/// A store of [`LIMIT_MAX_EDICTS`] edicts of an FTE program, `used` of them taken.
fn fte_store(used: usize) -> EdictStore {
    let mut store = EdictStore::new(fte_layout(), 0).unwrap();
    while store.num_edicts() < used {
        _ = store.alloc_fteqw(0.0).unwrap();
    }
    store
}

// spec FTEBI-15.1: a new entity takes the first number that is free, when it was freed in the first 2
// seconds or more than half a second ago, and else the next number
#[test]
fn fte_takes_the_first_number_free_for_long_enough() {
    let taken = |freed: f64, now: f64| {
        let mut store = fte_store(6);
        store
            .set_field(EdictNumber::new(3), 1, Slot::from_i32(7))
            .unwrap();
        store.free(EdictNumber::new(3), freed);
        store.free(EdictNumber::new(4), 0.0);
        let first = store.alloc_fteqw(now).unwrap();
        assert_eq!(store.field(first, 1), Some(Slot::ZERO));
        assert_eq!(store.is_free(first), Some(false));
        first.index()
    };
    assert_eq!(taken(1.0, 1.0), 3);
    assert_eq!(taken(10.0, 10.5), 4);
    assert_eq!(taken(10.0, 10.75), 3);
    let mut store = fte_store(6);
    store.free(EdictNumber::new(3), 10.0);
    assert_eq!(store.alloc_fteqw(10.0), Some(EdictNumber::new(6)));
    assert_eq!(store.num_edicts(), 7);
}

// spec FTEBI-15.1: when only the last number of all is left, it takes any that is free, and then none
#[test]
fn fte_leaves_the_last_number() {
    let mut store = fte_store(LIMIT_MAX_EDICTS - 1);
    store.free(EdictNumber::new(5), 10.0);
    assert_eq!(store.alloc_fteqw(10.0), Some(EdictNumber::new(5)));
    assert_eq!(store.alloc_fteqw(10.0), None);
    assert_eq!(store.num_edicts(), LIMIT_MAX_EDICTS - 1);
}

// spec FTEBI-15.7: an entity of a number is made new, and the numbers below it that were never used
// become free
#[test]
fn fte_takes_an_entity_by_its_number() {
    let mut store = fte_store(3);
    let (third, fifth) = (EdictNumber::new(3), EdictNumber::new(5));
    assert_eq!(store.alloc_index(fifth), Some(fifth));
    assert_eq!(store.num_edicts(), 6);
    assert_eq!(store.is_free(third), Some(true));
    assert_eq!(store.is_free(fifth), Some(false));
    store.set_field(fifth, 1, Slot::from_i32(7)).unwrap();
    assert_eq!(store.alloc_index(fifth), Some(fifth));
    assert_eq!(store.field(fifth, 1), Some(Slot::ZERO));
    assert_eq!(store.num_edicts(), 6);
    let last = EdictNumber::new(LIMIT_MAX_EDICTS - 1);
    assert_eq!(store.alloc_index(last), Some(last));
    assert_eq!(store.alloc_index(EdictNumber::new(LIMIT_MAX_EDICTS)), None);
    assert_eq!(store.alloc_index(EdictNumber::new(usize::MAX)), None);
}

// spec FTEBI-15.8: an entity is protected or open once a program has said so, and it stays so when it is
// freed and taken again
#[test]
fn an_entity_stays_protected() {
    let mut store = fte_store(3);
    let one = EdictNumber::new(1);
    assert_eq!(store.protection(one), None);
    store.protect(one, Protection::ReadOnly);
    store.free(one, 0.0);
    assert_eq!(store.alloc_fteqw(1.0), Some(one));
    assert_eq!(store.protection(one), Some(Protection::ReadOnly));
    assert_eq!(store.clone().protection(one), Some(Protection::ReadOnly));
    store.protect(one, Protection::Open);
    assert_eq!(store.protection(one), Some(Protection::Open));
}
