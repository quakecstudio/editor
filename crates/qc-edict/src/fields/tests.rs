// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use qc_progs::{Def, Format, Progs, ProgsFile, write};
use qc_types::{DefType, Etype, Slot};

use super::{FIELD, FLOAT, Fields, NoSuchField, STRING, VECTOR, number};

const ENTITY: DefType = DefType::Known(Etype::Entity);
/// The first global that is not a parameter or a return value.
const FIRST: usize = 28;
/// The fields of the program that runs.
const THERE: [(&str, DefType, u32); 6] = [
    ("health", FLOAT, 1),
    ("color", VECTOR, 2),
    ("color_x", FLOAT, 2),
    ("color_y", FLOAT, 3),
    ("color_z", FLOAT, 4),
    ("message", STRING, 5),
];
/// How many slots they take.
const SLOTS: u32 = 6;

/// A program: its fields with their numbers, and its globals with their values.
struct Spec<'a> {
    format: Format,
    fields: &'a [(&'a str, DefType, u32)],
    globals: &'a [(&'a str, DefType, u32)],
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            format: Format::Fte32,
            fields: &[],
            globals: &[],
        }
    }
}

/// What became of an added program.
struct Fitted {
    /// The slot of each field that the entities have.
    fields: Vec<(String, u32)>,
    /// The value of each global of the program.
    globals: Vec<u32>,
    /// What is printed.
    warnings: Vec<String>,
    /// Whether the program can run.
    result: Result<(), NoSuchField>,
}

impl Spec<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut file = ProgsFile {
            format: self.format,
            strings: vec![0],
            globals: vec![Slot::ZERO; FIRST],
            entityfields: i32::try_from(SLOTS).unwrap(),
            ..ProgsFile::default()
        };
        let mut def = |name: &str, kind: DefType, ofs: u32| {
            let s_name = i32::try_from(file.strings.len()).unwrap();
            file.strings.extend_from_slice(name.as_bytes());
            file.strings.push(0);
            Def {
                type_bits: u32::from(kind.number()),
                ofs,
                s_name,
            }
        };
        let fields = self.fields.iter();
        let fields: Vec<Def> = fields
            .map(|(name, kind, at)| def(name, *kind, *at))
            .collect();
        let globals = (number(FIRST)..).zip(self.globals);
        let globals: Vec<Def> = globals
            .map(|(at, (name, kind, _))| def(name, *kind, at))
            .collect();
        file.field_defs.push(Def::default());
        file.field_defs.extend(fields);
        file.global_defs.extend(globals);
        let values = self.globals.iter().map(|(_, _, value)| *value);
        file.globals.extend(values.map(Slot::from_bits));
        write(&file).unwrap()
    }

    /// The program added to one that has the fields [`THERE`].
    fn added(&self) -> Fitted {
        let there = Spec {
            fields: &THERE,
            ..Spec::default()
        };
        let (there, bytes) = (there.bytes(), self.bytes());
        let mut fields = Fields::of_program(&Progs::read(&there).unwrap(), []);
        assert_eq!(fields.end(), SLOTS);
        let added = Progs::read(&bytes).unwrap();
        let mut globals: Vec<Slot> = added.globals().iter().collect();
        let result = fields.fit(&added, &mut globals);
        let globals = globals.split_off(FIRST);
        let warnings = fields.take_warnings().into_iter();
        Fitted {
            fields: fields
                .iter()
                .map(|(name, _, slot)| (String::from_utf8_lossy(name).into_owned(), slot))
                .collect(),
            globals: globals.into_iter().map(Slot::bits).collect(),
            warnings: warnings
                .map(|line| String::from_utf8(line).unwrap())
                .collect(),
            result,
        }
    }
}

impl Fitted {
    /// The last field named `name`, which is the added program's when there are two.
    fn slot(&self, name: &str) -> u32 {
        let mut named = self.fields.iter().rev();
        named.find(|(field, _)| field == name).unwrap().1
    }
}

// spec FTEVM-24.4: a field is the one of its name that there is, or comes after the last, vectors
// first
// spec FTEVM-24.10: a global takes the number of the field of its name, or of the one that it holds
#[test]
fn fields_are_found_by_name() {
    let spec = Spec {
        fields: &[
            ("mine", FLOAT, 1),
            ("way", VECTOR, 2),
            ("health", FLOAT, 5),
            ("color", VECTOR, 6),
        ],
        globals: &[
            ("mine", FIELD, 1),
            ("way", FIELD, 2),
            (".health", FIELD, 5),
            ("color", FIELD, 6),
            ("held", FIELD, 5),
            ("none", FIELD, 0),
            ("number", FLOAT, 5),
        ],
        format: Format::Fte16,
    };
    let fitted = spec.added();
    assert_eq!(fitted.result, Ok(()));
    assert_eq!(fitted.slot("way"), SLOTS);
    assert_eq!(fitted.slot("way_z"), SLOTS + 2);
    assert_eq!(fitted.slot("mine"), SLOTS + 3);
    assert_eq!(fitted.globals, [SLOTS + 3, SLOTS, 1, 2, 1, 0, 5]);
    assert_eq!(fitted.warnings, [""; 0]);
}

// spec FTEVM-24.9: fields that share a number, or a part of a vector, keep sharing it
#[test]
fn a_union_stays_one() {
    let spec = Spec {
        fields: &[
            ("part", FLOAT, 7),
            ("whole", VECTOR, 5),
            ("also", ENTITY, 7),
            ("alone", FLOAT, 8),
        ],
        ..Spec::default()
    };
    let fitted = spec.added();
    assert_eq!(fitted.result, Ok(()));
    assert_eq!(fitted.slot("whole"), SLOTS);
    for shared in ["whole_z", "part", "also"] {
        assert_eq!(fitted.slot(shared), SLOTS + 2, "{shared}");
    }
    assert_eq!(fitted.slot("alone"), SLOTS + 3);
}

// spec FTEVM-24.9: a field of another type is a new one, but a vector's first part is not, and a
// float `message` says nothing
#[test]
fn a_field_of_another_type_is_a_new_one() {
    let spec = Spec {
        fields: &[
            ("health", STRING, 1),
            ("color", FLOAT, 2),
            ("message", FLOAT, 9),
        ],
        globals: &[
            ("health", FIELD, 1),
            ("color", FIELD, 2),
            ("message", FIELD, 9),
        ],
        ..Spec::default()
    };
    let fitted = spec.added();
    assert_eq!(fitted.result, Ok(()));
    assert_eq!(fitted.slot("health"), SLOTS);
    assert_eq!(fitted.slot("message"), SLOTS + 1);
    assert_eq!(fitted.globals, [SLOTS, 2, SLOTS + 1]);
    let line = "Field type mismatch on \"health\". 2 != 1\n";
    let warnings = fitted.warnings;
    assert!(!warnings.is_empty());
    assert!(
        warnings.iter().all(|warning| warning == line),
        "{warnings:?}"
    );
}

// spec FTEVM-24.10: only the 16-bit layouts pass over the dot of a global's name
#[test]
fn a_dot_is_passed_over_in_16_bits() {
    let spec = |format, value| Spec {
        fields: &[("health", FLOAT, 5)],
        globals: if value == 0 {
            &[(".health", FIELD, 0)]
        } else {
            &[(".health", FIELD, 9000)]
        },
        format,
    };
    for format in [Format::V6, Format::Fte16] {
        assert_eq!(spec(format, 0).added().globals, [1], "{format:?}");
    }
    for format in [Format::Fte32, Format::Uhexen2] {
        assert_eq!(spec(format, 0).added().globals, [0], "{format:?}");
        let error = spec(format, 9000).added().result.unwrap_err();
        assert_eq!(
            error.to_string(),
            "Global field var with no matching field \".health\", from offset 9000"
        );
    }
}

// spec FTEVM-24.9: the second half of a 64-bit field is no part of it, and a field that takes no
// slot shares its number too
#[test]
fn only_a_vector_has_parts() {
    let spec = Spec {
        fields: &[
            ("wide", DefType::Unknown(10), 1),
            ("half", FLOAT, 2),
            ("held", DefType::Unknown(14), 3),
            ("same", FLOAT, 3),
        ],
        ..Spec::default()
    };
    let fitted = spec.added();
    assert_eq!(fitted.slot("wide"), SLOTS);
    assert_eq!(fitted.slot("half"), SLOTS + 2);
    assert_eq!(fitted.slot("held"), SLOTS + 3);
    assert_eq!(fitted.slot("same"), SLOTS + 3);
}

// spec FTEVM-24.9: a vector has three parts, and what follows it is a field of its own
#[test]
fn what_follows_a_vector_is_no_part_of_it() {
    let spec = Spec {
        fields: &[
            ("color", VECTOR, 1),
            ("last", FLOAT, 3),
            ("after", FLOAT, 4),
        ],
        ..Spec::default()
    };
    let fitted = spec.added();
    let color = fitted.slot("color");
    assert_eq!(fitted.slot("last"), color + 2);
    assert_eq!(fitted.slot("after"), SLOTS);
}

// spec FTEVM-24.12: a field takes the slots of its type
#[test]
fn a_field_takes_the_slots_of_its_type() {
    for (kind, slots) in [(8, 1), (9, 1), (10, 2), (12, 2), (13, 3), (14, 0), (19, 1)] {
        let spec = Spec {
            fields: &[("wide", DefType::Unknown(kind), 1), ("next", FLOAT, 9)],
            ..Spec::default()
        };
        let fitted = spec.added();
        assert_eq!(fitted.slot("wide"), SLOTS, "{kind}");
        assert_eq!(fitted.slot("next"), SLOTS + slots, "{kind}");
    }
}

// spec FTEVM-24.9: only a `message` that was a string and is a float says nothing
#[test]
fn a_message_of_another_type_is_told() {
    let spec = |fields| Spec {
        fields,
        ..Spec::default()
    };
    let told = spec(&[("message", ENTITY, 1)]).added().warnings;
    assert_eq!(told, ["Field type mismatch on \"message\". 1 != 4\n"]);
    let names: [(&str, DefType, u32); 1] = [("title", STRING, 1)];
    let first = spec(&names).bytes();
    let second = spec(&[("title", FLOAT, 1)]).bytes();
    let mut fields = Fields::of_program(&Progs::read(&first).unwrap(), []);
    fields.fit(&Progs::read(&second).unwrap(), &mut []).unwrap();
    let told = fields.take_warnings();
    assert_eq!(told, [b"Field type mismatch on \"title\". 1 != 2\n"]);
}

// spec FTEVM-24.10: a global that holds 0 holds no field yet, also in a program with no fields
#[test]
fn a_global_may_hold_no_field_yet() {
    let none = ProgsFile {
        format: Format::Fte32,
        strings: b"\0held\0".to_vec(),
        globals: vec![Slot::ZERO; FIRST + 1],
        global_defs: vec![Def {
            type_bits: u32::from(FIELD.number()),
            ofs: number(FIRST),
            s_name: 1,
        }],
        ..ProgsFile::default()
    };
    let bytes = write(&none).unwrap();
    let mut globals = vec![Slot::ZERO; FIRST + 1];
    let fitted = Fields::default().fit(&Progs::read(&bytes).unwrap(), &mut globals);
    assert_eq!(fitted, Ok(()));
    assert_eq!(globals, vec![Slot::ZERO; FIRST + 1]);
}

// spec FTEVM-24.10: a number means the field that this program has there, not one of the program
// before it
#[test]
fn each_program_numbers_its_own_fields() {
    let first = Spec {
        fields: &[("first", FLOAT, 1)],
        ..Spec::default()
    };
    let second = Spec {
        fields: &[("second", FLOAT, 1)],
        globals: &[("held", FIELD, 1)],
        ..Spec::default()
    };
    let (first, second) = (first.bytes(), second.bytes());
    let mut fields = Fields::default();
    fields.fit(&Progs::read(&first).unwrap(), &mut []).unwrap();
    let second = Progs::read(&second).unwrap();
    let mut globals: Vec<Slot> = second.globals().iter().collect();
    fields.fit(&second, &mut globals).unwrap();
    let slots: Vec<(Vec<u8>, u32)> = fields
        .iter()
        .map(|(name, _, slot)| (name.to_vec(), slot))
        .collect();
    let named = slots.iter().find(|(name, _)| name == b"second").unwrap();
    assert_eq!(globals.last().unwrap().bits(), named.1);
}

// spec FTEVM-24.10: a global that holds the number of no field keeps it in a 16-bit layout, and stops
// a program of a 32-bit one
#[test]
fn a_global_may_name_no_field() {
    let spec = |format| Spec {
        fields: &[("mine", FLOAT, 1)],
        globals: &[("lost", FIELD, 9000)],
        format,
    };
    for format in [Format::V6, Format::Fte16] {
        let fitted = spec(format).added();
        assert_eq!((fitted.result, fitted.globals), (Ok(()), vec![9000]));
    }
    for format in [Format::Fte32, Format::Uhexen2] {
        let error = spec(format).added().result.unwrap_err();
        assert_eq!(
            error.to_string(),
            "Global field var with no matching field \"lost\", from offset 9000"
        );
    }
}
