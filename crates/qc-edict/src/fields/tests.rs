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

/// The slot of each field that the entities have, the value of each global, and what is printed.
type Fitted = (Vec<(String, u32)>, Vec<u32>, Vec<String>);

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
    fn added(&self) -> Result<Fitted, NoSuchField> {
        let there = Spec {
            fields: &THERE,
            ..Spec::default()
        };
        let (there, bytes) = (there.bytes(), self.bytes());
        let mut fields = Fields::of_program(&Progs::read(&there).unwrap(), []);
        assert_eq!(fields.end(), SLOTS);
        let added = Progs::read(&bytes).unwrap();
        let mut globals: Vec<Slot> = added.globals().iter().collect();
        fields.fit(&added, &mut globals)?;
        let globals = globals.split_off(FIRST);
        let warnings = fields.take_warnings().into_iter();
        Ok((
            fields
                .iter()
                .map(|(name, _, slot)| (String::from_utf8_lossy(name).into_owned(), slot))
                .collect(),
            globals.into_iter().map(Slot::bits).collect(),
            warnings
                .map(|line| String::from_utf8(line).unwrap())
                .collect(),
        ))
    }
}

/// The last field named `name` of `fields`, which is the added program's when there are two.
fn slot(fields: &[(String, u32)], name: &str) -> u32 {
    let mut named = fields.iter().rev();
    named.find(|(field, _)| field == name).unwrap().1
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
        ..Spec::default()
    };
    let (fields, globals, warnings) = spec.added().unwrap();
    assert_eq!(slot(&fields, "way"), SLOTS);
    assert_eq!(slot(&fields, "way_z"), SLOTS + 2);
    assert_eq!(slot(&fields, "mine"), SLOTS + 3);
    assert_eq!(globals, [SLOTS + 3, SLOTS, 1, 2, 1, 0, 5]);
    assert_eq!(warnings, [""; 0]);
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
    let (fields, _, _) = spec.added().unwrap();
    assert_eq!(slot(&fields, "whole"), SLOTS);
    for shared in ["whole_z", "part", "also"] {
        assert_eq!(slot(&fields, shared), SLOTS + 2, "{shared}");
    }
    assert_eq!(slot(&fields, "alone"), SLOTS + 3);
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
    let (fields, globals, warnings) = spec.added().unwrap();
    assert_eq!(slot(&fields, "health"), SLOTS);
    assert_eq!(slot(&fields, "message"), SLOTS + 1);
    assert_eq!(globals, [SLOTS, 2, SLOTS + 1]);
    let line = "Field type mismatch on \"health\". 2 != 1\n";
    assert!(!warnings.is_empty());
    assert!(
        warnings.iter().all(|warning| warning == line),
        "{warnings:?}"
    );
}

// spec FTEVM-24.10: a global that holds the number of no field keeps it in id's format, and stops a
// program of FTE's format
#[test]
fn a_global_may_name_no_field() {
    let spec = |format| Spec {
        fields: &[("mine", FLOAT, 1)],
        globals: &[("lost", FIELD, 9000)],
        format,
    };
    let (_, globals, _) = spec(Format::V6).added().unwrap();
    assert_eq!(globals, [9000]);
    for format in [Format::Fte16, Format::Fte32] {
        let error = spec(format).added().unwrap_err();
        assert_eq!(
            error.to_string(),
            "Global field var with no matching field \"lost\", from offset 9000"
        );
    }
}
