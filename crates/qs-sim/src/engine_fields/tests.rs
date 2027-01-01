// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine's fields in a program's bytes.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a program that does not read is a failure"
)]

use qc_progs::{
    Def, Engine, Game, GameProfile, H2_PROGS_V112_CRC, Progs, ProgsFile, ReadOptions, write,
};
use qc_types::{Etype, NumberType, ValueType};

use super::{add_engine_fields, define};

/// A program for the definitions `crc` with `slots` field slots and the fields `fields`.
fn program(crc: i32, slots: i32, fields: &[(&str, ValueType, u32)]) -> Vec<u8> {
    let mut file = ProgsFile {
        crc,
        entityfields: slots,
        strings: vec![0],
        ..ProgsFile::default()
    };
    let none = ("", ValueType::Id(Etype::Void), 0);
    for (name, kind, slot) in core::iter::once(&none).chain(fields) {
        define(&mut file, name, *kind, *slot);
    }
    write(&file).unwrap()
}

fn on(game: Game, engine: Engine) -> GameProfile {
    GameProfile::new(game, engine).unwrap()
}

/// The field `name` of the program `bytes`.
fn field(bytes: &[u8], name: &str) -> Option<Def> {
    let progs = Progs::read_with(bytes, ReadOptions::UNCHECKED).unwrap();
    progs.ed_find_field(name.as_bytes())
}

// spec FTEBI-16.9: the engine's fields come after the program's own, each with room of its own
#[test]
fn a_program_gets_the_fields_that_it_lacks() {
    let float = ValueType::Id(Etype::Float);
    let quake = ProgsFile::default().crc;
    let own = [("scale", float, 200), ("mine", float, 201)];
    let bytes = add_engine_fields(program(quake, 202, &own), on(Game::Quake, Engine::Fteqw));
    assert_eq!(field(&bytes, "scale").unwrap().ofs, 200);
    assert_eq!(field(&bytes, "mine").unwrap().ofs, 201);
    let gravity = field(&bytes, "gravity").unwrap();
    assert!(gravity.ofs >= 202, "{gravity:?}");
    let contents = field(&bytes, "hitcontentsmaski").unwrap();
    assert_eq!(
        contents.type_bits,
        u32::from(NumberType::Integer.number()),
        "a whole number"
    );

    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let room = u32::try_from(progs.header().entityfields).unwrap();
    let mut slots: Vec<u32> = Vec::new();
    for def in progs.field_defs() {
        let name = progs.string(def.s_name).unwrap();
        let is_part = [b"_x", b"_y", b"_z"]
            .iter()
            .any(|part| name.ends_with(*part));
        let size = if def.type_bits == u32::from(Etype::Vector.number()) {
            3
        } else {
            1
        };
        // The system's fields lie where the engine has them.
        if def.ofs >= 202 && !is_part {
            slots.extend(def.ofs..def.ofs + size);
        }
    }
    let wanted: Vec<u32> = (202..room).collect();
    assert_eq!(slots, wanted, "no slot is shared, and none is left out");
}

// spec FTEBI-16.9: a vector's parts have names, and a system field keeps its place
#[test]
fn a_vector_has_three_parts() {
    let quake = ProgsFile::default().crc;
    let bytes = add_engine_fields(program(quake, 105, &[]), on(Game::Quake, Engine::Fteqw));
    let slot = |name| field(&bytes, name).unwrap().ofs;
    let first = slot("gravitydir");
    let parts = ["gravitydir_x", "gravitydir_y", "gravitydir_z"];
    assert_eq!(parts.map(slot), [first, first + 1, first + 2]);
    // `entvars_t` has `origin` after seven floats and vectors (EDICT-3.1).
    assert_eq!([slot("origin"), slot("origin_z")], [10, 12]);
    assert!(slot("scale") >= 105);

    let hexen2 = program(H2_PROGS_V112_CRC, 200, &[]);
    let bytes = add_engine_fields(hexen2, on(Game::Hexen2, Engine::Fteqw));
    assert!(field(&bytes, "scale").unwrap().ofs < 200, "Hexen II's own");
}

// spec FTEBI-16.1: the engine's fields are first in the list, then the program's own vectors with
// their parts, then the rest in its order
#[test]
fn the_list_has_ftes_order() {
    let (float, vector) = (ValueType::Id(Etype::Float), ValueType::Id(Etype::Vector));
    let own = [
        ("mine", float, 105),
        ("place_y", float, 107),
        ("place", vector, 106),
        ("place_x", float, 106),
        ("place_z", float, 108),
        ("yours", float, 109),
        ("items", float, 110),
    ];
    let quake = ProgsFile::default().crc;
    let bytes = add_engine_fields(program(quake, 111, &own), on(Game::Quake, Engine::Fteqw));
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let names: Vec<&[u8]> = progs
        .field_defs()
        .iter()
        .map(|def| progs.string(def.s_name).unwrap())
        .collect();
    let first: [&[u8]; 6] = [
        b"",
        b"modelindex",
        b"absmin",
        b"absmin_x",
        b"absmin_y",
        b"absmin_z",
    ];
    assert!(names.starts_with(&first), "{names:?}");
    let last: [&[u8]; 6] = [
        b"place", b"place_x", b"place_y", b"place_z", b"mine", b"yours",
    ];
    assert!(names.ends_with(&last), "{names:?}");
    let items = names.iter().filter(|name| **name == b"items");
    assert_eq!(items.count(), 1, "the program's own, in the engine's place");
}

// spec FTEBI-16.9: no other engine adds a field, and what is no program is left alone
#[test]
fn other_programs_stay_as_they_are() {
    let quake = ProgsFile::default().crc;
    let bytes = program(quake, 105, &[]);
    for engine in [Engine::Vanilla, Engine::VkQuake] {
        assert_eq!(
            add_engine_fields(bytes.clone(), on(Game::Quake, engine)),
            bytes
        );
    }
    let broken = b"no program".to_vec();
    let fteqw = on(Game::Quake, Engine::Fteqw);
    assert_eq!(add_engine_fields(broken.clone(), fteqw), broken);
    // The slot of a field of version 6 has 16 bits.
    let full = program(quake, 65_500, &[]);
    assert_eq!(add_engine_fields(full.clone(), fteqw), full);
}
