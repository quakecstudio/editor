// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use qc_progs::{Def, Format, Progs, ProgsFile, write};
use qc_types::{DefType, Slot};

use super::{ENTITY, FitError, FittedProgram, added_name};
use crate::EdictLayout;
use crate::fields::{FIELD, FLOAT, STRING, VECTOR, number};
use crate::system::{SysField, SysGlobal};

/// The first global that is not a parameter or a return value.
const FIRST: usize = 28;

/// A client program: its fields with their numbers, and its globals with their values.
struct Spec<'a> {
    format: Format,
    fields: &'a [(&'a str, DefType, u32)],
    globals: &'a [(&'a str, DefType, u32)],
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            format: Format::V6,
            fields: &[],
            globals: &[],
        }
    }
}

impl Spec<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut file = ProgsFile {
            format: self.format,
            strings: vec![0],
            globals: vec![Slot::ZERO; FIRST],
            ..ProgsFile::default()
        };
        file.field_defs.push(Def {
            type_bits: 0,
            ofs: 0,
            s_name: 0,
        });
        for (name, kind, value) in self.fields {
            let s_name = added_name(&mut file.strings, name.as_bytes());
            file.field_defs.push(Def {
                type_bits: u32::from(kind.number()),
                ofs: *value,
                s_name,
            });
        }
        for (name, kind, value) in self.globals {
            let s_name = added_name(&mut file.strings, name.as_bytes());
            file.global_defs.push(Def {
                type_bits: u32::from(kind.number()),
                ofs: number(file.globals.len()),
                s_name,
            });
            file.globals.push(Slot::from_bits(*value));
        }
        write(&file).unwrap()
    }

    fn fitted(&self) -> FittedProgram {
        FittedProgram::new(&Progs::read(&self.bytes()).unwrap()).unwrap()
    }
}

/// The value of the global `name`.
fn global(progs: &Progs<'_>, name: &str) -> u32 {
    let def = progs.ed_find_global(name.as_bytes()).unwrap();
    let slot = usize::try_from(def.ofs).unwrap();
    progs.globals().get(slot).unwrap().bits()
}

fn field(progs: &Progs<'_>, name: &str) -> u32 {
    progs.ed_find_field(name.as_bytes()).unwrap().ofs
}

fn system(field: SysField) -> u32 {
    number(field.slot())
}

// spec FTEVM-23.1: the engine's fields are there without being declared, id's where id has them
// spec FTEVM-23.2: a declared field of the engine's is the engine's, and its global names it
// spec FTEVM-23.4: a global takes the number of its field
#[test]
fn a_programs_fields_go_where_the_engine_has_them() {
    let spec = Spec {
        fields: &[
            ("mine", FLOAT, 1),
            ("origin", VECTOR, 2),
            ("origin_x", FLOAT, 2),
            ("origin_y", FLOAT, 3),
            ("drawmask", FLOAT, 5),
        ],
        globals: &[
            ("mine", FIELD, 1),
            ("origin", FIELD, 2),
            (".drawmask", FIELD, 5),
            ("copy_of_origin", FIELD, 2),
            ("origin_y", FIELD, 3),
            ("unset", FIELD, 9000),
        ],
        ..Spec::default()
    };
    let fitted = spec.fitted();
    let progs = Progs::read(fitted.bytes()).unwrap();
    assert_eq!(field(&progs, "origin"), system(SysField::Origin));
    assert_eq!(field(&progs, "nextthink"), system(SysField::Nextthink));
    assert_eq!(global(&progs, "origin"), system(SysField::Origin));
    assert_eq!(global(&progs, "copy_of_origin"), system(SysField::Origin));
    assert_eq!(global(&progs, "origin_y"), system(SysField::Origin) + 1);
    assert_eq!(global(&progs, ".drawmask"), field(&progs, "drawmask"));
    assert_eq!(global(&progs, "mine"), field(&progs, "mine"));
    assert_eq!(
        i32::try_from(field(&progs, "mine")).unwrap() + 1,
        progs.header().entityfields
    );
    assert_eq!(global(&progs, "unset"), 9000);
    assert!(fitted.warnings().is_empty());
}

// spec FTEVM-23.4: a global that holds the number of no field stops a program of FTE's format
#[test]
fn a_global_of_no_field_stops_the_program() {
    let spec = Spec {
        fields: &[("mine", FLOAT, 1)],
        globals: &[("lost", FIELD, 9000)],
        format: Format::Fte32,
    };
    let error = FittedProgram::new(&Progs::read(&spec.bytes()).unwrap()).unwrap_err();
    assert_eq!(
        error,
        FitError::NoSuchField {
            global: b"lost".to_vec(),
            field: 9000
        }
    );
    assert!(error.to_string().contains("\"lost\", from offset 9000"));
}

// spec FTEVM-23.2: fields that share a number, or a part of a vector, keep sharing it
#[test]
fn a_union_stays_one() {
    let spec = Spec {
        format: Format::Fte32,
        fields: &[
            ("part", FLOAT, 7),
            ("whole", VECTOR, 5),
            ("also", ENTITY, 7),
            ("alone", FLOAT, 8),
        ],
        ..Spec::default()
    };
    let fitted = spec.fitted();
    let progs = Progs::read(fitted.bytes()).unwrap();
    let whole = field(&progs, "whole");
    assert_eq!(field(&progs, "whole_z"), whole + 2);
    assert_eq!(field(&progs, "part"), whole + 2);
    assert_eq!(field(&progs, "also"), whole + 2);
    assert!(field(&progs, "alone") > whole + 2);
}

// spec FTEVM-23.3: a field of another type is the program's own, except the first part of a vector
#[test]
fn a_field_of_another_type_is_the_programs_own() {
    let spec = Spec {
        fields: &[
            ("health", STRING, 1),
            ("color", FLOAT, 2),
            ("message", FLOAT, 3),
        ],
        globals: &[
            ("health", FIELD, 1),
            ("color", FIELD, 2),
            ("message", FIELD, 3),
        ],
        ..Spec::default()
    };
    let fitted = spec.fitted();
    let progs = Progs::read(fitted.bytes()).unwrap();
    assert_ne!(global(&progs, "health"), system(SysField::Health));
    assert_ne!(global(&progs, "message"), system(SysField::Message));
    assert_eq!(global(&progs, "color"), field(&progs, "color_x"));
    let warned: Vec<&[u8]> = fitted.warnings().iter().map(Vec::as_slice).collect();
    let line: &[u8] = b"Field type mismatch on \"health\". 2 != 1\n";
    assert!(warned.iter().all(|warning| *warning == line) && !warned.is_empty());
}

// spec FTEVM-23.6: a menu's entities have the fields that it declares, then the engine's three
#[test]
fn a_menus_fields_are_its_own_and_three_of_the_engines() {
    let menu = |fields: &[(&str, DefType, u32)]| {
        let spec = Spec {
            fields,
            globals: &[("mine", FIELD, 4)],
            ..Spec::default()
        };
        let fitted = FittedProgram::for_menu(&Progs::read(&spec.bytes()).unwrap()).unwrap();
        assert!(fitted.warnings().is_empty());
        let progs = Progs::read(fitted.bytes()).unwrap();
        let names: Vec<String> = progs
            .field_defs()
            .iter()
            .map(|def| String::from_utf8_lossy(progs.string(def.s_name).unwrap()).into_owned())
            .collect();
        assert_eq!(global(&progs, "mine"), field(&progs, "mine"));
        assert_eq!(field(&progs, "origin"), system(SysField::Origin));
        names
    };
    let declared = [
        ("health", STRING, 1),
        ("mine", FLOAT, 4),
        ("place", VECTOR, 5),
    ];
    assert_eq!(
        menu(&declared),
        [
            "place",
            "place_x",
            "place_y",
            "place_z",
            "",
            "health",
            "mine",
            "model",
            "origin",
            "origin_x",
            "origin_y",
            "origin_z",
            "skinobject"
        ]
    );
    let declared = [
        ("skinobject", FLOAT, 1),
        ("mine", FLOAT, 4),
        ("origin", VECTOR, 5),
        ("model", STRING, 8),
    ];
    assert_eq!(
        menu(&declared),
        [
            "origin",
            "origin_x",
            "origin_y",
            "origin_z",
            "",
            "skinobject",
            "mine",
            "model"
        ]
    );
}

// spec FTEVM-23.5: the engine finds a global by its name, and keeps the ones it needs itself
#[test]
fn globals_are_found_by_name() {
    let spec = Spec {
        globals: &[("time", FLOAT, 0), ("self", ENTITY, 0)],
        ..Spec::default()
    };
    let fitted = spec.fitted();
    let progs = Progs::read(fitted.bytes()).unwrap();
    let layout = EdictLayout::for_client_program(&progs).unwrap();
    let defs = layout.system_defs();
    assert_eq!(defs.global_slot(SysGlobal::Time), Some(FIRST));
    assert_eq!(defs.global_slot_named("self"), Some(FIRST + 1));
    assert_eq!(defs.global_slot(SysGlobal::Serverflags), None);
    assert_eq!(defs.global_slot_named("serverflags"), None);
    let normal = defs.global_slot_named("trace_plane_normal").unwrap();
    assert!(normal + 2 < progs.globals().len());
    assert!(progs.ed_find_global(b"input_angles").is_some());
}
