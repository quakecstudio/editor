// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_ValueString, PR_UglyValueString, ED_WriteGlobals, PR_SaveCallStack, ED_ParseEval, ED_ParseEpair, PR_SaveEnt, PR_RestoreEnt, ED_ParseEdict, ED_FindFunction
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_cmdlib.c, QCC_COM_Parse

//! How FTE writes a value as text and reads it back, and an entity with it (FTEBI-16).

use std::borrow::Cow;

use qc_edict::EdictNumber;
use qc_progs::{Def, Progs};
use qc_types::Slot;
use qc_vm::convert::{double_to_float, double_to_long, float_to_int, int_to_float};
use qc_vm::{InProgram, Machine, ProgramNumber, StringValue};
use qs_bytes::atof::{atof, strtod};
use qs_bytes::integer::{strtoll, strtoull};
use qs_bytes::stdio::format_f;

use crate::engine_state::EngineState;
use crate::printf::general;
use crate::userinfo::atoi;
use qs_bytes::cursor::Cursor;

/// `sizeof(line)-2`, how long the text of a string may get.
const LONGEST_TEXT: usize = 4096 - 2;
/// `sizeof(string)` in `ED_ParseEval`, for the text of a vector.
const VECTOR_TEXT: usize = 128;
/// `sizeof(qcc_token)`.
const LONGEST_WORD: usize = 1024;
/// `sizeof(keyname)`.
const LONGEST_KEY: usize = 256;
/// Where the number of the program is in the value of a function.
const PROGRAM_SHIFT: u32 = 24;
/// The number of the function in its value.
const FUNCTION_MASK: i32 = 0x00ff_ffff;
/// The most slots a value has.
const MOST_SLOTS: usize = 3;

/// The type of a field, `etype_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FteType {
    Void,
    String,
    Float,
    Vector,
    Entity,
    Field,
    Function,
    Pointer,
    Integer,
    Uint,
    Int64,
    Uint64,
    Double,
    /// A type that no field has.
    Other(u16),
}

impl FteType {
    /// The types that FTE's engine knows, in the order of their numbers.
    const ALL: [Self; 13] = [
        Self::Void,
        Self::String,
        Self::Float,
        Self::Vector,
        Self::Entity,
        Self::Field,
        Self::Function,
        Self::Pointer,
        Self::Integer,
        Self::Uint,
        Self::Int64,
        Self::Uint64,
        Self::Double,
    ];

    /// The type of number `number`.
    #[must_use]
    pub fn from_number(number: u16) -> Self {
        Self::ALL
            .get(usize::from(number))
            .copied()
            .unwrap_or(Self::Other(number))
    }

    /// The type of the field or global `def`.
    #[must_use]
    pub fn of(def: Def) -> Self {
        Self::from_number(def.def_type().number())
    }

    /// `type_size`: how many slots a value has.
    #[must_use]
    pub const fn slots(self) -> usize {
        match self {
            Self::Vector => MOST_SLOTS,
            Self::Int64 | Self::Uint64 | Self::Double => 2,
            Self::Void
            | Self::String
            | Self::Float
            | Self::Entity
            | Self::Field
            | Self::Function
            | Self::Pointer
            | Self::Integer
            | Self::Uint
            | Self::Other(_) => 1,
        }
    }

    /// `ED_ParseEval`'s numbers.
    fn loose_number(self, text: &[u8]) -> Value {
        match self {
            Self::Float => Value::new(&[Slot::from_f32(double_to_float(atof(text)))]),
            Self::Double => Value::wide(atof(text).to_le_bytes()),
            Self::Entity => Value::of_int(atoi(text.strip_prefix(b"entity ").unwrap_or(text))),
            Self::Vector => {
                let text = text.get(..VECTOR_TEXT.saturating_sub(1)).unwrap_or(text);
                let mut parts = text.split(|byte| *byte == b' ');
                Value([(); MOST_SLOTS].map(|()| {
                    let part = parts.next().unwrap_or_default();
                    Slot::from_f32(double_to_float(atof(part)))
                }))
            }
            _ => self.strict_number(text).value.unwrap_or_default(),
        }
    }

    /// `ED_ParseEpair`'s numbers.
    fn strict_number(self, text: &[u8]) -> Read {
        let signed = |make: fn(i64) -> Value| {
            let (number, taken) = strtoll(text);
            Read::before(make(number), rest_of(text, taken))
        };
        let unsigned = |make: fn(u64) -> Value| {
            let (number, taken) = strtoull(text);
            Read::before(make(number), rest_of(text, taken))
        };
        match self {
            Self::Float => {
                let (number, taken) = strtod(text);
                let value = Value::new(&[Slot::from_f32(double_to_float(number))]);
                Read::before(value, rest_of(text, taken))
            }
            Self::Double => {
                let (number, taken) = strtod(text);
                Read::before(Value::wide(number.to_le_bytes()), rest_of(text, taken))
            }
            Self::Integer => signed(|number| Value::of_int(low(number))),
            Self::Int64 => signed(|number| Value::wide(number.to_le_bytes())),
            Self::Entity | Self::Uint => {
                unsigned(|number| Value::of_int(low(number.cast_signed())))
            }
            Self::Uint64 => unsigned(|number| Value::wide(number.to_le_bytes())),
            Self::Vector => {
                let mut rest = text;
                let value = Value([(); MOST_SLOTS].map(|()| {
                    let (number, taken) = strtod(rest);
                    rest = rest_of(rest, taken);
                    Slot::from_f32(double_to_float(number))
                }));
                Read::before(value, rest)
            }
            Self::Void
            | Self::String
            | Self::Field
            | Self::Function
            | Self::Pointer
            | Self::Other(_) => Read::REFUSED,
        }
    }
}

/// Where a field is in an entity, in slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldSlot(usize);

impl FieldSlot {
    #[must_use]
    pub const fn new(slot: usize) -> Self {
        Self(slot)
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }

    /// The slot of part `part` of a vector.
    #[must_use]
    pub const fn part(self, part: usize) -> Self {
        Self(self.0.saturating_add(part))
    }
}

/// A value of an entity's field or of a global: as many slots as its type has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Value([Slot; MOST_SLOTS]);

impl Value {
    /// The value in `slots`, whose missing ones are 0.
    #[must_use]
    pub fn new(slots: &[Slot]) -> Self {
        let mut value = Self::default();
        for (to, from) in value.0.iter_mut().zip(slots) {
            *to = *from;
        }
        value
    }

    pub(super) fn of_int(value: i32) -> Self {
        Self::new(&[Slot::from_i32(value)])
    }

    fn wide(bytes: [u8; 8]) -> Self {
        let [a, b, c, d, e, f, g, h] = bytes;
        Self::new(&[
            Slot::from_i32(i32::from_le_bytes([a, b, c, d])),
            Slot::from_i32(i32::from_le_bytes([e, f, g, h])),
        ])
    }

    /// The value as a `float`.
    #[must_use]
    pub const fn float(self) -> f32 {
        self.first().as_f32()
    }

    /// The value as an `int`: a string, an entity, a field or a function.
    #[must_use]
    pub const fn int(self) -> i32 {
        self.first().as_i32()
    }

    /// Whether `other` is the same value of type `etype`: the same number, or the same bits for
    /// one that is no number with a point.
    #[must_use]
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEBI-15.5: find_list finds the same number, so 0 finds -0"
    )]
    pub fn is_same(self, other: Self, etype: FteType) -> bool {
        match etype {
            FteType::Float | FteType::Vector => {
                let mut pairs = self.slots(etype).iter().zip(other.slots(etype));
                pairs.all(|(one, two)| one.as_f32() == two.as_f32())
            }
            FteType::Double => {
                f64::from_le_bytes(self.eight()) == f64::from_le_bytes(other.eight())
            }
            _ => self.slots(etype) == other.slots(etype),
        }
    }

    const fn first(self) -> Slot {
        let [first, ..] = self.0;
        first
    }

    fn eight(self) -> [u8; 8] {
        let [low, high, _] = self.0;
        let [a, b, c, d] = low.as_i32().to_le_bytes();
        let [e, f, g, h] = high.as_i32().to_le_bytes();
        [a, b, c, d, e, f, g, h]
    }

    /// The slots that a value of type `etype` has.
    #[must_use]
    pub fn slots(&self, etype: FteType) -> &[Slot] {
        self.0.get(..etype.slots()).unwrap_or(&self.0)
    }

    pub(crate) fn is_zero(self, etype: FteType) -> bool {
        self.slots(etype).iter().all(|slot| *slot == Slot::ZERO)
    }
}

/// How a text is read as a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// `ED_ParseEval`: what follows a number is passed over.
    Loose,
    /// `ED_ParseEpair`: a text with more than the number is refused, though the number is stored.
    Strict,
}

/// A text read as a value: what to store, and whether the text was right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Read {
    /// `None` when nothing is stored.
    pub value: Option<Value>,
    pub is_right: bool,
}

impl Read {
    const REFUSED: Self = Self {
        value: None,
        is_right: false,
    };

    const fn right(value: Value) -> Self {
        Self {
            value: Some(value),
            is_right: true,
        }
    }

    /// `value`, whose text ends with `rest`.
    fn before(value: Value, rest: &[u8]) -> Self {
        Self {
            value: Some(value),
            is_right: after_blanks(rest).is_empty(),
        }
    }
}

/// `text` from its first byte that is no space or tab.
fn after_blanks(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|byte| !matches!(byte, b' ' | b'\t'));
    start
        .and_then(|start| text.get(start..))
        .unwrap_or_default()
}

/// `text` after the `taken` bytes that a number took.
fn rest_of(text: &[u8], taken: usize) -> &[u8] {
    text.get(taken..).unwrap_or_default()
}

/// The low 32 bits of a C `long`, which has 64.
const fn low(value: i64) -> i32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    i32::from_le_bytes([a, b, c, d])
}

/// `%i` of a number that is whole, else `%f`.
fn number_text(value: f64, whole: i64) -> String {
    if long_to_double(whole).total_cmp(&(value + 0.0)).is_eq() {
        whole.to_string()
    } else {
        format_f(value)
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "spec FTEBI-16.2: C compares the double with (double)(pint64_t) of itself"
)]
const fn long_to_double(value: i64) -> f64 {
    value as f64
}

/// A program and its engine, as its values name parts of them.
pub struct Values<'r, 'p> {
    pub machine: &'r mut Machine,
    pub progs: &'r Progs<'p>,
    pub engine: &'r mut EngineState,
}

impl Values<'_, '_> {
    /// `PR_StringToNative`: the text of the string `value`, empty and with a warning for a value
    /// that names none (FTEVM-5.2).
    pub fn text_of(&mut self, value: i32) -> Vec<u8> {
        let warning = match StringValue::of(value) {
            StringValue::Address => {
                if let Some(text) = self.machine.string(self.progs, value) {
                    return text.into_owned();
                }
                "invalid string offset"
            }
            kind @ (StringValue::Temporary | StringValue::Static) => {
                if let Some(text) = self.engine.strings.text(value) {
                    return text.to_vec();
                }
                match kind {
                    StringValue::Temporary => "invalid temp string",
                    StringValue::Static | StringValue::Address => "invalid static string",
                }
            }
        };
        self.engine
            .fte
            .print(format!("{warning} {value:x}\n").as_bytes());
        Vec::new()
    }

    /// The fields of the program that have a name, in its order (FTEBI-16.1).
    pub fn fields(&self) -> Vec<(Vec<u8>, Def)> {
        let name = |def: &Def| self.machine.string(self.progs, def.s_name);
        let fields = self.machine.field_defs(self.progs).into_iter();
        fields
            .filter_map(|def| Some((name(&def)?.into_owned(), def)))
            .filter(|(name, _)| !name.is_empty())
            .collect()
    }

    /// The field that a program names `name`.
    fn field_named(&self, name: &[u8]) -> Option<Def> {
        self.machine.find_field(self.progs, name)
    }

    /// The value that field `def` of entity `number` has.
    #[must_use]
    pub fn field(&self, number: EdictNumber, def: Def) -> Value {
        let fields = self.machine.edicts().fields(number).unwrap_or_default();
        let slots = usize::try_from(def.ofs)
            .ok()
            .and_then(|start| fields.get(start..))
            .unwrap_or_default();
        Value::new(slots.get(..FteType::of(def).slots()).unwrap_or(slots))
    }

    /// Sets field `def` of entity `number`.
    pub fn set_field(&mut self, number: EdictNumber, def: Def, value: Value) {
        let Ok(start) = usize::try_from(def.ofs) else {
            return;
        };
        for (place, slot) in value.slots(FteType::of(def)).iter().enumerate() {
            // A slot past the entity's fields is not written.
            let _written =
                self.machine
                    .edicts_mut()
                    .set_field(number, start.saturating_add(place), *slot);
        }
    }

    /// `PR_UglyValueString`: `value` as a saved game has it (FTEBI-16.2).
    pub fn text(&mut self, etype: FteType, value: Value) -> Vec<u8> {
        let int = value.int();
        let text = match etype {
            FteType::String => return escaped(&self.text_of(int)),
            FteType::Function => return self.function_text(int),
            FteType::Field => {
                let named = self.machine.field_name(self.progs, int);
                return named.unwrap_or_else(|| b"bad field 5".to_vec());
            }
            FteType::Void => "void".to_owned(),
            FteType::Entity | FteType::Integer => int.to_string(),
            FteType::Uint => int.cast_unsigned().to_string(),
            FteType::Int64 => i64::from_le_bytes(value.eight()).to_string(),
            FteType::Uint64 => u64::from_le_bytes(value.eight()).to_string(),
            FteType::Pointer if int == 0 => "0".to_owned(),
            FteType::Pointer => format!("{int:#x}"),
            FteType::Float => {
                let number = value.float();
                number_text(f64::from(number), i64::from(float_to_int(number)))
            }
            FteType::Double => {
                let number = f64::from_le_bytes(value.eight());
                number_text(number, double_to_long(number))
            }
            FteType::Vector => vector_text(value.0.map(Slot::as_f32)),
            FteType::Other(number) => format!("bad type {number}"),
        };
        text.into_bytes()
    }

    /// `PR_ValueString`: `value` as a person reads it (FTEBI-16.8).
    pub fn shown(&mut self, etype: FteType, value: Value) -> Vec<u8> {
        let int = value.int();
        let text = match etype {
            FteType::String => return self.text_of(int),
            FteType::Entity => {
                let name = self
                    .field_named(b"classname")
                    .zip(usize::try_from(int).ok().map(EdictNumber::new))
                    .filter(|(_, number)| self.machine.edicts().fields(*number).is_some())
                    .map(|(def, number)| self.field(number, def).int());
                let Some(name) = name else {
                    return format!("entity {int}").into_bytes();
                };
                let name = self.text_of(name);
                return [format!("entity {int}(").as_bytes(), &name, b")"].concat();
            }
            FteType::Function if int == 0 => "NULL function".to_owned(),
            FteType::Function => {
                let program = int.cast_unsigned() >> PROGRAM_SHIFT;
                let index = int & FUNCTION_MASK;
                let number = ProgramNumber::of_function(int);
                // FTE holds the number of the function against the first program's, whichever
                // program it is in.
                let functions = self.progs.functions().len();
                let is_past = usize::try_from(index).map_or(true, |index| index >= functions);
                match self.machine.function_name(self.progs, int) {
                    _ if !self.machine.has_program(number) => {
                        format!("Bad function {program}:{index}")
                    }
                    Some(name) if !is_past => {
                        return [format!("{program}:").as_bytes(), &*name, b"()"].concat();
                    }
                    Some(_) | None => format!("bad function {program}:{index}\n"),
                }
            }
            FteType::Field => {
                let named = self.machine.field_name(self.progs, int);
                let named = named.unwrap_or_else(|| b"???".to_vec());
                return [b".", &*named, format!(" (#{int})").as_bytes()].concat();
            }
            FteType::Void => "void type".to_owned(),
            FteType::Float => general(f64::from(value.float())),
            FteType::Double => general(f64::from_le_bytes(value.eight())),
            FteType::Vector => {
                let [x, y, z] = value.0.map(|slot| general(f64::from(slot.as_f32())));
                format!("'{x} {y} {z}'")
            }
            FteType::Integer
            | FteType::Uint
            | FteType::Int64
            | FteType::Uint64
            | FteType::Pointer => return self.text(etype, value),
            FteType::Other(number) => format!("(bad type {number})"),
        };
        text.into_bytes()
    }

    /// The value of the global `def`.
    fn global(&self, def: Def) -> Value {
        let slots = usize::try_from(def.ofs)
            .ok()
            .and_then(|start| self.machine.globals().get(start..))
            .unwrap_or_default();
        Value::new(slots.get(..FteType::of(def).slots()).unwrap_or(slots))
    }

    /// The name that the machine has at `s_name`.
    fn name(&self, s_name: i32) -> Vec<u8> {
        let name = self.machine.string(self.progs, s_name);
        name.map_or_default(Cow::into_owned)
    }

    /// `ED_WriteGlobals`: a line for each global of program `number` that is saved (FTEBI-16.8).
    pub fn globals_text(&mut self, number: ProgramNumber) -> Vec<u8> {
        let mut out = Vec::new();
        for def in self.machine.global_defs(self.progs, number) {
            let name = &*self.name(def.s_name);
            let etype = FteType::of(def);
            let is_kept = matches!(
                etype,
                FteType::String
                    | FteType::Float
                    | FteType::Double
                    | FteType::Integer
                    | FteType::Uint
                    | FteType::Int64
                    | FteType::Uint64
                    | FteType::Entity
                    | FteType::Vector
                    | FteType::Function
            );
            if name.is_empty()
                || !def.is_save_global()
                || !is_kept
                || matches!(name, [.., b'_', b'x'..=b'z'])
            {
                continue;
            }
            let value = self.global(def);
            let text = self.text(etype, value);
            let is_first =
                etype == FteType::Function && self.is_first_function(number, name, value.int());
            if !is_first {
                out.extend([b"\"", name, b"\" \"", &text, b"\"\n"].concat());
            }
        }
        out
    }

    /// Whether `function` is what the global `name` of program `number` held at first: the function
    /// of that name in the program, or in the first program when this one has none.
    fn is_first_function(&self, number: ProgramNumber, name: &[u8], function: i32) -> bool {
        let is_in = ProgramNumber::of_function(function);
        let own = |number| {
            let named = self.machine.function_name(self.progs, function);
            is_in == number && named.is_none_or(|named| named.is_empty() || named == name)
        };
        let within = InProgram::Number(number);
        own(number)
            || own(ProgramNumber::FIRST)
                && self
                    .machine
                    .function_index(self.progs, name, within)
                    .is_none()
    }

    /// The parameters and locals of the function that the programs name `value`, a line for each.
    pub fn locals_text(&mut self, value: i32) -> Vec<u8> {
        let mut out = Vec::new();
        let Some(function) = self.machine.function(self.progs, value) else {
            return out;
        };
        let defs = self
            .machine
            .global_defs(self.progs, ProgramNumber::of_function(value));
        let mut slot = function.parm_start;
        let end = slot.saturating_add(function.locals);
        while slot < end {
            let ofs = u32::try_from(slot).ok();
            let def = defs.iter().find(|def| Some(def.ofs) == ofs);
            let Some(def) = def.copied() else {
                let value = self.machine.global(slot).unwrap_or(Slot::ZERO);
                let (int, float) = (value.as_i32(), format_f(f64::from(value.as_f32())));
                out.extend(format!("\t\tofs{slot} {int} // {float}\n").bytes());
                slot = slot.saturating_add(1);
                continue;
            };
            let etype = FteType::of(def);
            let value = self.global(def);
            let name = &*self.name(def.s_name);
            if etype == FteType::Entity {
                let entity = format!("\" \"entity {}\"\n", value.int());
                out.extend([b"\t\t\"", name, entity.as_bytes()].concat());
            } else {
                let text = self.shown(etype, value);
                out.extend([b"\t\t\"", name, b"\"\t\"", &text, b"\"\n"].concat());
            }
            let slots = if etype == FteType::Vector {
                MOST_SLOTS
            } else {
                1
            };
            slot = slot.saturating_add(i32::try_from(slots).unwrap_or(1));
        }
        out
    }

    /// The same as `PR_StackTrace` shows them (CSM-31.7).
    pub fn locals_shown(&mut self, value: i32) -> Vec<Vec<u8>> {
        let mut lines = Vec::new();
        let Some(function) = self.machine.function(self.progs, value) else {
            return lines;
        };
        let program = ProgramNumber::of_function(value);
        let defs = self.machine.global_defs(self.progs, program);
        let mut unnamed = Vec::new();
        let first = function.parm_start;
        let end = first.saturating_add(function.locals);
        // Each parameter by its number and its size, for those that have no name.
        let mut parm_at = first;
        for (n, size) in (0..function.numparms).zip(function.parm_size) {
            unnamed.push((n, parm_at, i32::from(size)));
            parm_at = parm_at.saturating_add(i32::from(size));
        }
        let mut slot = first;
        while slot < end {
            let ofs = u32::try_from(slot).ok();
            let def = defs.iter().find(|def| Some(def.ofs) == ofs);
            let mut slots = 1;
            if let Some(def) = def.copied() {
                let etype = FteType::of(def);
                let value = self.global(def);
                let name = self.name(def.s_name);
                let text = self.shown(etype, value);
                lines.push([b"    ", &*name, b": ", &text, b"\n"].concat());
                if etype == FteType::Vector {
                    slots = MOST_SLOTS;
                }
            } else {
                let number = |slot: i32| self.machine.global(slot).unwrap_or(Slot::ZERO);
                let shown = |slot: i32| general(f64::from(number(slot).as_f32()));
                let whole = number(slot).as_i32();
                let parm = unnamed
                    .iter()
                    .find(|(_, at, size)| (*at..at.saturating_add(*size)).contains(&slot));
                let line = match parm {
                    Some((n, _, size)) if usize::try_from(*size) == Ok(MOST_SLOTS) => {
                        slots = MOST_SLOTS;
                        let [x, y, z] = [0, 1, 2].map(|part| shown(slot.saturating_add(part)));
                        format!("    arg{n}({slot}): [{x}, {y}, {z}]\n")
                    }
                    Some((n, _, _)) => format!("    arg{n}({slot}): {}==={whole}\n", shown(slot)),
                    None => format!("     unk({slot}): {}==={whole}\n", shown(slot)),
                };
                lines.push(line.into_bytes());
            }
            slot = slot.saturating_add(i32::try_from(slots).unwrap_or(1));
        }
        lines
    }

    /// A function as the number of its program and its name.
    fn function_text(&self, value: i32) -> Vec<u8> {
        if !self.machine.has_program(ProgramNumber::of_function(value)) {
            return format!("BAD FUNCTION INDEX: {value:#x}").into_bytes();
        }
        let program = value.cast_unsigned() >> PROGRAM_SHIFT;
        let name = if ProgramNumber::is_no_function(value) {
            Vec::new()
        } else {
            let name = self.machine.function_name(self.progs, value);
            name.unwrap_or_else(|| b"CORRUPT FUNCTION POINTER".to_vec())
        };
        [format!("{program}:").as_bytes(), &*name].concat()
    }

    /// `ED_FindFunction`: the value of the function that `name` names, with the number of its
    /// program and a `:` before it or without.
    fn function_value(&self, name: &[u8]) -> Option<i32> {
        let mut parts = name.splitn(2, |byte| *byte == b':');
        let (first, second) = (parts.next()?, parts.next());
        let (program, name) = match second {
            Some(name) => (atoi(first), name),
            None => (0, first),
        };
        let within = InProgram::Number(ProgramNumber::new(program)?);
        self.machine.function_index(self.progs, name, within)
    }

    /// `text` read as a value of `etype` (FTEBI-16.3, FTEBI-16.4).
    pub fn read(&mut self, etype: FteType, text: &[u8], reading: Reading) -> Read {
        match etype {
            FteType::String => {
                let string = self.engine.strings.set_temp(text.to_vec());
                Read::right(Value::of_int(string))
            }
            FteType::Field => match self.field_named(text) {
                Some(def) => Read::right(Value::of_int(def.ofs.cast_signed())),
                None => self.not_found("field", text),
            },
            FteType::Function => {
                // `N:` names no function.
                if matches!(text, [_, b':']) {
                    return Read::right(Value::default());
                }
                match self.function_value(text) {
                    Some(function) => Read::right(Value::of_int(function)),
                    None => self.not_found("function", text),
                }
            }
            FteType::Void | FteType::Pointer | FteType::Other(_) => Read::REFUSED,
            FteType::Float
            | FteType::Vector
            | FteType::Entity
            | FteType::Integer
            | FteType::Uint
            | FteType::Int64
            | FteType::Uint64
            | FteType::Double => match reading {
                Reading::Loose => Read::right(etype.loose_number(text)),
                Reading::Strict => etype.strict_number(text),
            },
        }
    }

    fn not_found(&mut self, what: &str, name: &[u8]) -> Read {
        let message = [b"Can't find ", what.as_bytes(), b" ", name, b"\n"].concat();
        self.engine.fte.print(&message);
        Read::REFUSED
    }

    /// `PR_SaveEnt`: entity `number` as `{`, a line for each field that is not 0, and `}`
    /// (FTEBI-16.5).
    pub fn entity_text(&mut self, number: EdictNumber) -> Vec<u8> {
        let mut out = b"{\n".to_vec();
        for (name, def) in self.fields() {
            let is_component = name.len() > 2 && matches!(&*name, [.., b'_', b'x'..=b'z']);
            let etype = FteType::of(def);
            let value = self.field(number, def);
            if is_component || value.is_zero(etype) {
                continue;
            }
            let name = if name.windows(2).any(|pair| pair == b"::") {
                if !name.starts_with(b":") {
                    // `class::field`, which is written as the class of the entity names it.
                    continue;
                }
                self.name_in_class(number, def).unwrap_or(name)
            } else {
                name
            };
            let text = self.text(etype, value);
            out.extend([b"\"", &*name, b"\" \"", &text, b"\"\n"].concat());
        }
        out.extend(b"}\n");
        out
    }

    /// The name that the class of entity `number` gives field `def`: a field after it, of the same
    /// place, whose name starts with the `classname` and `:`.
    fn name_in_class(&mut self, number: EdictNumber, def: Def) -> Option<Vec<u8>> {
        let class = self.field_named(b"classname")?;
        let class = self.field(number, class).int();
        let class = self.text_of(class);
        self.fields()
            .into_iter()
            .skip_while(|(_, other)| *other != def)
            .skip(1)
            .filter(|(_, other)| other.ofs == def.ofs)
            .map(|(name, _)| name)
            .find(|name| {
                name.strip_prefix(class.as_slice())
                    .is_some_and(|rest| rest.starts_with(b":"))
            })
    }

    /// `ED_ParseEdict`: sets the fields of entity `number` from the pairs of names and values at
    /// the start of `text`, after its `{` (FTEBI-16.6).
    pub fn read_pairs(&mut self, number: EdictNumber, text: &[u8]) -> Pairs {
        let mut words = Cursor { text, at: 0 };
        let mut has_pair = false;
        let mut nest: u32 = 1;
        loop {
            let key = words.next_word();
            let word = key.as_deref().unwrap_or_default();
            if word.first() == Some(&b'}') {
                nest = nest.saturating_sub(1);
                if nest == 0 {
                    break;
                }
                continue;
            }
            if word == b"{" {
                nest = nest.saturating_add(1);
            }
            let Some(mut key) = key else {
                return self.unfinished("EOF without closing brace");
            };
            if nest > 1 {
                continue;
            }
            key.truncate(LONGEST_KEY.saturating_sub(1));
            while key.last() == Some(&b' ') {
                key.pop();
            }
            let Some(value) = words.next_word() else {
                return self.unfinished("EOF without closing brace");
            };
            if value.first() == Some(&b'}') {
                return self.unfinished("closing brace without data");
            }
            has_pair = true;
            self.read_pair(number, &key, value);
        }
        Pairs::Read {
            length: words.at,
            has_pair,
        }
    }

    fn unfinished(&mut self, message: &str) -> Pairs {
        self.engine
            .fte
            .print(format!("ED_ParseEntity: {message}\n").as_bytes());
        Pairs::Unfinished
    }

    /// Sets the field that `key` names to the value `text`.
    fn read_pair(&mut self, number: EdictNumber, key: &[u8], mut text: Vec<u8>) {
        let map_key = MapKey::named(number, key);
        if key.starts_with(b"_") {
            self.keep(number, map_key, text);
            return;
        }
        let mut field = None;
        if key == b"angle" {
            field = self.field_named(b"angles");
            if field.is_some() {
                text = format!("0 {} 0", format_f(atof(&text))).into_bytes();
            }
        }
        let field = field.or_else(|| self.field_named(key)).or_else(|| {
            (key == b"light")
                .then(|| self.field_named(b"light_lev"))
                .flatten()
        });
        let Some(field) = field else {
            // The client reads the sky and the fog.
            if map_key.is_some() || matches!(key, b"sky" | b"fog") {
                self.keep(number, map_key, text);
            } else if self.engine.cvars.value("developer").unwrap_or(0.0) != 0.0 {
                self.engine
                    .fte
                    .print(&[b"'", key, b"' is not a field\n"].concat());
            }
            return;
        };
        let read = self.read(FteType::of(field), &text, Reading::Strict);
        if let Some(value) = read.value {
            self.set_field(number, field, value);
        }
        if !read.is_right {
            self.keep(number, map_key, text);
        }
    }

    /// Keeps the text of a key that the server reads, until it does.
    fn keep(&mut self, entity: EdictNumber, key: Option<MapKey>, text: Vec<u8>) {
        if let Some(key) = key {
            self.engine.fte.map_keys.push(MapPair { entity, key, text });
        }
    }
}

/// A key of an entity's text that the server reads itself where no field takes it (FTEBI-49.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKey {
    TrailEffect,
    EmitEffect,
    SkyRoom,
    Midi,
    CdTrack,
}

impl MapKey {
    /// `SV_BadField`: what `key` is on `entity`.
    fn named(entity: EdictNumber, key: &[u8]) -> Option<Self> {
        match key {
            b"traileffect" => return Some(Self::TrailEffect),
            b"emiteffect" => return Some(Self::EmitEffect),
            _ => {}
        }
        let key = key.strip_prefix(b"_").unwrap_or(key);
        let is_world = entity == EdictNumber::WORLD;
        if is_world && key.eq_ignore_ascii_case(b"MIDI") {
            Some(Self::Midi)
        } else if is_world && key.eq_ignore_ascii_case(b"CD") {
            Some(Self::CdTrack)
        } else {
            (key == b"skyroom").then_some(Self::SkyRoom)
        }
    }
}

/// One of those keys as an entity has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapPair {
    pub entity: EdictNumber,
    pub key: MapKey,
    pub text: Vec<u8>,
}

/// What [`Values::read_pairs`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pairs {
    /// The text ended before the `}`.
    Unfinished,
    Read {
        /// The bytes up to the `}` and with it.
        length: usize,
        /// Whether there was a pair at all.
        has_pair: bool,
    },
}

/// `text` as it stands between quotes in a saved game.
fn escaped(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for byte in text {
        if out.len() >= LONGEST_TEXT {
            break;
        }
        match byte {
            b'\n' => out.extend(b"\\n"),
            b'"' => out.extend(b"\\\""),
            b'\\' => out.extend(b"\\\\"),
            byte => out.push(*byte),
        }
    }
    out
}

fn vector_text(vector: [f32; 3]) -> String {
    let whole = vector.map(float_to_int);
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEBI-16.2: C compares each float with its own whole part"
    )]
    let is_whole = whole.map(int_to_float) == vector;
    if is_whole {
        let [x, y, z] = whole;
        format!("{x} {y} {z}")
    } else {
        let [x, y, z] = vector.map(|part| general(f64::from(part)));
        format!("{x} {y} {z}")
    }
}

/// The words of a text of entities.
pub trait EntityWords {
    /// `QCC_COM_Parse`: the next word, `None` at the end of the text.
    fn next_word(&mut self) -> Option<Vec<u8>>;
    /// A word between quotes, the first of which has been read. A new line ends it when the byte
    /// before is a `"` that had a `\`.
    fn quoted_word(&mut self, word: &mut Vec<u8>);
}

impl EntityWords for Cursor<'_> {
    fn next_word(&mut self) -> Option<Vec<u8>> {
        loop {
            match (self.peek(0), self.peek(1)) {
                (0, _) => return None,
                (byte, _) if is_white(byte) => self.skip(1),
                (b'/', b'/') => {
                    while !matches!(self.peek(0), 0 | b'\n') {
                        self.skip(1);
                    }
                }
                (b'/', b'*') => {
                    while self.peek(1) != 0 && (self.peek(0), self.peek(1)) != (b'*', b'/') {
                        self.skip(1);
                    }
                    self.skip(2);
                }
                _ => break,
            }
        }
        let mut word = Vec::new();
        match self.peek(0) {
            b'"' => {
                self.skip(1);
                self.quoted_word(&mut word);
            }
            byte if is_word(byte) => {
                self.skip(1);
                word.push(byte);
            }
            _ => loop {
                word.push(self.take());
                let next = self.peek(0);
                if next == 0 || next == b'"' || is_word(next) || is_white(next) {
                    break;
                }
            },
        }
        word.truncate(LONGEST_WORD.saturating_sub(1));
        Some(word)
    }

    fn quoted_word(&mut self, word: &mut Vec<u8>) {
        loop {
            let byte = match (self.take(), self.peek(0)) {
                (b'"' | 0, _) => return,
                (b'\\', mark @ (b'"' | b'\\' | b'n' | b'r' | b't')) => {
                    self.skip(1);
                    match mark {
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        mark => mark,
                    }
                }
                (b'\n' | b'\r', _) if word.last() == Some(&b'"') => return,
                (byte, _) => byte,
            };
            word.push(byte);
        }
    }
}

const fn is_white(byte: u8) -> bool {
    matches!(byte, b' ' | b'\r' | b'\n' | b'\t' | 0x0b)
}

/// Whether `byte` is a word of its own.
const fn is_word(byte: u8) -> bool {
    matches!(byte, b'{' | b'}' | b')' | b'(' | b'\'' | b':' | b',')
}
