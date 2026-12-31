// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! FTE's opcodes in `qc-vm` against FTEQW's own virtual machine (FTEVM).
//!
//! A [`Program`] is a progs.dat, the values its globals and fields start with, and the function to
//! run. The FTE oracle (`oracles/fte/fte.c`) runs one from two files, [`Program::progs`] and
//! [`Program::init`]; [`Program::run`] runs it in `qc-vm` with the same builtins. Both give a trace
//! of what each statement changed ([`Outcome`]), and [`Outcome::lines`] writes a trace as text, so
//! two runs agree when their lines do.
//!
//! The programs come from two places: the vectors of `docs/spec/vectors/fte-vm/` ([`vectors`]) and
//! random ones ([`generate`]).

pub mod generate;
pub mod oracle;
#[cfg(test)]
mod tests;
pub mod vectors;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use crate::scenario::DIFF_DEFAULT_SEED;
use qc_builtins::engine_state::Rng;
use qc_edict::{EdictCapacity, EdictNumber};
use qc_progs::{
    Def, Engine, Format, Function, GameProfile, Op, Progs, ProgsFile, ReadError, ReadOptions,
    Statement, write,
};
use qc_trace::{Changes, Record, Trace as TraceData};
use qc_types::{Etype, Slot};
use qc_vm::trace::{Detail, Trace};
use qc_vm::{Builtins, Context, LIMIT_NUM_BUILTINS, Machine, MachineError, RunError, ServerState};

/// `self`, in id's `globalvars_t`.
const SELF: u32 = 28;

/// `time`.
const TIME: u32 = 31;

/// The global slot of the first argument, `OFS_PARM0`.
const PARM0: i32 = 4;

/// The builtin that runs the function in the first argument.
const BUILTIN_RUN: u32 = 2;

/// The builtin that returns a temporary string with the text of the first argument.
const BUILTIN_TEMP: u32 = 3;

/// The value of temporary string 0, `STRING_TEMP`.
const STRING_TEMP: i32 = i32::MIN;

/// The multiple a temporary string's size is rounded up to (FTEVM-11.3).
const TEMP_ALIGN: usize = 4;

/// What the entities of a program's run are made for, FTE's `QS_MAX_EDICTS`.
const MAX_EDICTS: usize = 600;

/// The largest number either way from 0 that [`Outcome::lines`] writes as a whole number.
const SMALL_WHOLE: u32 = 65536;

/// The most characters a float may take before [`Outcome::lines`] writes its bits.
const SHORT_FLOAT: usize = 9;

/// Field slots of every entity: id's 105 system fields and five more.
const ENTITY_FIELDS: u32 = 110;

/// The last of them, which has a definition so that FTE gives every entity them all
/// (FTEVM-2.4).
const LAST_FIELD: u32 = ENTITY_FIELDS - 1;

/// The zeros in the string table that a pointer may write to.
const STRING_ROOM: usize = 64;

/// A value a global or field starts with, which each virtual machine works out for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitValue {
    /// These 32 bits.
    Bits(u32),
    /// The value of entity `n`.
    Entity(u32),
    /// The address of a global slot.
    Global(u32),
    /// The address of a field slot of an entity.
    Field(u32, u32),
}

impl fmt::Display for InitValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bits(bits) => write!(f, "bits {bits:x}"),
            Self::Entity(number) => write!(f, "entity {number}"),
            Self::Global(slot) => write!(f, "address {slot}"),
            Self::Field(entity, field) => write!(f, "pointer {entity} {field}"),
        }
    }
}

/// Where a value goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A global slot.
    Global(u32),
    /// A field slot of an entity.
    Field(u32, u32),
}

/// The string table and the definitions of a program being made.
#[derive(Clone, Debug)]
struct Tables {
    strings: Vec<u8>,
    global_defs: Vec<Def>,
    field_defs: Vec<Def>,
}

impl Tables {
    /// The empty string, and the definitions the oracle needs: `self`, `time` and a last field.
    fn new() -> Self {
        let mut tables = Self {
            strings: vec![0],
            global_defs: vec![Def::default()],
            field_defs: vec![Def::default()],
        };
        tables.global(Etype::Entity, SELF, b"self");
        tables.global(Etype::Float, TIME, b"time");
        tables.field(LAST_FIELD, b"last_field");
        tables
    }

    /// Adds a string and gives its offset.
    fn string(&mut self, text: &[u8]) -> i32 {
        let offset = i32::try_from(self.strings.len()).unwrap_or(0);
        self.strings.extend(text);
        self.strings.push(0);
        offset
    }

    /// Adds zeros for a pointer to write to and gives the first one's address, a multiple of 4.
    fn room(&mut self) -> u32 {
        let start = self.strings.len().next_multiple_of(TEMP_ALIGN);
        self.strings.resize(start.saturating_add(STRING_ROOM), 0);
        u32::try_from(start).unwrap_or(0)
    }

    /// Defines a global.
    fn global(&mut self, kind: Etype, ofs: u32, name: &[u8]) {
        let s_name = self.string(name);
        self.global_defs.push(Def {
            type_bits: kind.number().into(),
            ofs,
            s_name,
        });
    }

    /// Defines a field.
    fn field(&mut self, ofs: u32, name: &[u8]) {
        let s_name = self.string(name);
        self.field_defs.push(Def {
            type_bits: Etype::Float.number().into(),
            ofs,
            s_name,
        });
    }

    /// The progs.dat of these tables; each function gets a name, `f` and its number, unless it has
    /// one.
    fn program(
        mut self,
        format: Format,
        statements: Vec<Statement>,
        mut functions: Vec<Function>,
        globals: Vec<Slot>,
    ) -> ProgsFile {
        for (number, function) in functions.iter_mut().enumerate().skip(1) {
            if function.s_name == 0 {
                function.s_name = self.string(format!("f{number}").as_bytes());
            }
        }
        ProgsFile {
            format,
            entityfields: ENTITY_FIELDS.cast_signed(),
            statements,
            global_defs: self.global_defs,
            field_defs: self.field_defs,
            functions,
            strings: self.strings,
            globals,
            ..ProgsFile::default()
        }
    }
}

/// A program to run in both virtual machines.
#[derive(Clone, Debug)]
pub struct Program {
    /// The progs.dat.
    pub file: ProgsFile,
    /// How many entities there are, the world included.
    pub edicts: u32,
    /// Whether the program may write to the world.
    pub server: ServerState,
    /// The function to run.
    pub entry: i32,
    /// What globals and fields hold once the program is loaded, besides what the file says.
    pub initial: Vec<(Place, InitValue)>,
}

/// Why a program could not be run at all.
#[derive(Debug)]
pub enum Refused {
    /// The tables do not make a progs.dat.
    Write(qc_progs::WriteError),
    /// The progs.dat does not load.
    Read(ReadError),
    /// The machine cannot hold it.
    Machine(MachineError),
    /// The trace cannot say it.
    Trace(qc_trace::TraceError),
    /// An initial value names a slot, field or entity there is none of.
    Initial(Place),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Write(error) => write!(f, "the program cannot be written: {error}"),
            Self::Read(error) => write!(f, "the program cannot be read: {error}"),
            Self::Machine(error) => write!(f, "the program cannot be loaded: {error}"),
            Self::Trace(error) => write!(f, "the program cannot be traced: {error}"),
            Self::Initial(place) => write!(f, "an initial value at {place:?}, which is not there"),
        }
    }
}

impl std::error::Error for Refused {}

/// What a run did.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// Every statement and what it changed.
    pub trace: TraceData,
    /// What the virtual machine printed, one line each.
    pub warnings: Vec<String>,
}

impl Program {
    /// The bytes of the progs.dat.
    ///
    /// # Errors
    ///
    /// [`Refused::Write`] when a table does not fit the format.
    pub fn progs(&self) -> Result<Vec<u8>, Refused> {
        write(&self.file).map_err(Refused::Write)
    }

    /// The oracle's second file, whose lines `read_init` of `oracles/fte/fte.c` reads.
    #[must_use]
    pub fn init(&self) -> String {
        let mut lines = vec![
            format!("edicts {}", self.edicts),
            format!("entry {}", self.entry),
        ];
        match self.server {
            ServerState::Loading => lines.push("loading".to_owned()),
            ServerState::Active => {}
        }
        lines.extend(self.initial.iter().map(|(place, value)| match place {
            Place::Global(slot) => format!("global {slot} {value}"),
            Place::Field(entity, field) => format!("field {entity} {field} {value}"),
        }));
        lines.push(String::new());
        lines.join("\n")
    }

    /// Runs the program in `qc-vm`.
    ///
    /// # Errors
    ///
    /// [`Refused`] when it does not load. An error of the run is a record of the trace.
    pub fn run(&self) -> Result<Outcome, Refused> {
        let bytes = self.progs()?;
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).map_err(Refused::Read)?;
        let capacity = EdictCapacity::at_least_ids(MAX_EDICTS);
        // FTEVM-1.1: FTEQW's opcodes, on the first game that FTEQW plays.
        let profile = GameProfile::first_of(Engine::Fteqw);
        let mut machine =
            Machine::with_profile(&progs, 0, capacity, profile).map_err(Refused::Machine)?;
        machine
            .edicts_mut()
            .set_num_edicts(usize::try_from(self.edicts).unwrap_or(MAX_EDICTS));
        for (place, value) in &self.initial {
            self.place(&mut machine, *place, *value)
                .ok_or(Refused::Initial(*place))?;
        }
        let mut trace = Trace::new(&machine, &progs, Detail::Changes).map_err(Refused::Trace)?;
        let mut builtins = Stubs {
            temps: Vec::new(),
            rng: Rng::new(DIFF_DEFAULT_SEED),
            warnings: Vec::new(),
        };
        // The trace has the error.
        let _ended =
            machine.execute_program(&progs, self.server, &mut builtins, &mut trace, self.entry);
        Ok(Outcome {
            trace: trace.finish(),
            warnings: builtins.warnings,
        })
    }

    /// Stores one initial value.
    fn place(&self, machine: &mut Machine, place: Place, value: InitValue) -> Option<()> {
        let number = |entity: u32| Some(EdictNumber::new(usize::try_from(entity).ok()?));
        let slot = {
            let layout = machine.edicts().layout();
            match value {
                InitValue::Bits(bits) => Slot::from_bits(bits),
                InitValue::Entity(entity) => {
                    Slot::from_bits(layout.entity_value(number(entity)?)?.bits().cast_unsigned())
                }
                InitValue::Global(slot) => {
                    let start = layout.fte_memory()?.globals();
                    let within = slot.checked_mul(u32::try_from(size_of::<Slot>()).ok()?)?;
                    Slot::from_bits(start.checked_add(within)?)
                }
                InitValue::Field(entity, field) => Slot::from_bits(
                    layout
                        .pointer_value(number(entity)?, usize::try_from(field).ok()?)?
                        .bits()
                        .cast_unsigned(),
                ),
            }
        };
        match place {
            Place::Global(global) => machine.set_global(i32::try_from(global).ok()?, slot).ok(),
            Place::Field(entity, field) => machine
                .edicts_mut()
                .set_field(number(entity)?, usize::try_from(field).ok()?, slot)
                .ok(),
        }
    }
}

/// The builtins of `oracles/fte/fte.c`: one runs a function, one makes a temporary string, and the
/// others say how they were called.
#[derive(Debug)]
struct Stubs {
    /// The temporary strings, with the zeros after each.
    temps: Vec<Vec<u8>>,
    /// C's `rand` (DIFF-6.2).
    rng: Rng,
    warnings: Vec<String>,
}

impl Stubs {
    /// The place in `temps` of the string `value`.
    fn temp(value: i32) -> Option<usize> {
        usize::try_from(value.checked_sub(STRING_TEMP)?).ok()
    }

    /// The text of any string value, up to its NUL.
    fn text(&self, context: &Context<'_, '_>, value: i32) -> Vec<u8> {
        match self.engine_string(value) {
            Some(text) => text.to_vec(),
            None => context
                .machine_view()
                .string(context.progs(), value)
                .unwrap_or_default()
                .into_owned(),
        }
    }

    /// `PR_TempString`: a new temporary string.
    fn make(&mut self, mut text: Vec<u8>) -> Option<i32> {
        let size = text
            .len()
            .checked_add(1)?
            .checked_next_multiple_of(TEMP_ALIGN)?;
        text.resize(size, 0);
        let number = i32::try_from(self.temps.len()).ok()?;
        self.temps.push(text);
        STRING_TEMP.checked_add(number)
    }
}

impl Builtins for Stubs {
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        let argument = context.machine_view().global(PARM0).unwrap_or(Slot::ZERO);
        let argc = u16::try_from(context.machine_view().argc()).unwrap_or(u16::MAX);
        let whole = argument.bits().cast_signed();
        let results = match number {
            BUILTIN_RUN => return context.execute_program(self, whole),
            BUILTIN_TEMP => {
                let text = self.text(context, whole);
                let value = self.make(text).unwrap_or(0);
                [Some(Slot::from_bits(value.cast_unsigned())), None]
            }
            _ => [Some(Slot::from_f32(f32::from(argc))), Some(argument)],
        };
        for (slot, value) in (1..).zip(results) {
            if let Some(value) = value {
                // Slots 1 and 2 are in every program that has a first argument.
                let _stored = context.machine().set_global(slot, value);
            }
        }
        Ok(())
    }

    fn engine_string(&self, value: i32) -> Option<&[u8]> {
        self.temps
            .get(Self::temp(value)?)?
            .split(|byte| *byte == 0)
            .next()
    }

    fn limit(&self) -> Option<u32> {
        Some(LIMIT_NUM_BUILTINS)
    }

    fn rand(&mut self) -> Option<u32> {
        Some(self.rng.next_rand())
    }

    fn engine_buffer(&mut self, value: i32) -> Option<&mut Vec<u8>> {
        self.temps.get_mut(Self::temp(value)?)
    }

    fn warn(&mut self, message: &str) {
        self.warnings.extend(message.lines().map(ToOwned::to_owned));
    }
}

/// The two slots of a 64-bit number, the low half first.
const fn words(value: u64) -> [u32; 2] {
    let [a, b, c, d, high @ ..] = value.to_le_bytes();
    [u32::from_le_bytes([a, b, c, d]), u32::from_le_bytes(high)]
}

/// `bits` as [`Outcome::lines`] writes them: `i5` for a small whole number, a decimal for a short
/// float, and the bits of anything else.
fn value_text(bits: u32) -> String {
    let whole = bits.cast_signed();
    let float = f32::from_bits(bits);
    if bits == 0 {
        return "0".to_owned();
    }
    if whole.unsigned_abs() < SMALL_WHOLE {
        return format!("i{whole}");
    }
    if float.is_nan() {
        return "nan".to_owned();
    }
    let decimal = float.to_string();
    if decimal.len() > SHORT_FLOAT || float == 0.0 {
        format!("{bits:#010x}")
    } else {
        decimal
    }
}

/// The name of the opcode numbered `number`, or the number when no opcode has it.
fn opcode_text(number: u16) -> String {
    Op::from_number(u32::from(number)).map_or_else(|| number.to_string(), |op| op.name().to_owned())
}

/// The changes of a record, each after a space.
fn changes_text(changes: &Changes) -> String {
    let globals = changes
        .globals()
        .iter()
        .map(|change| format!(" {}={}", change.slot, value_text(change.bits)));
    let fields = changes.fields().iter().map(|change| {
        format!(
            " e{}.{}={}",
            change.edict,
            change.field,
            value_text(change.bits)
        )
    });
    globals.chain(fields).collect()
}

impl Outcome {
    /// The run as text, a line for each record and then one for each warning. Every NaN is written
    /// the same way (VM-4.3).
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let records = self.trace.records.iter().filter_map(|record| {
            Some(match record {
                Record::Run { function, changes } => {
                    format!("run {function}{}", changes_text(changes))
                }
                Record::Step(step) => {
                    let builtin = step
                        .builtin
                        .map_or_else(String::new, |number| format!(" builtin={number}"));
                    let opcode = opcode_text(step.opcode);
                    let changes = changes_text(&step.changes);
                    format!("{} {opcode}{builtin}{changes}", step.statement)
                }
                Record::Exit { changes } => format!("exit{}", changes_text(changes)),
                Record::Error {
                    statement,
                    message,
                    changes,
                    ..
                } => {
                    let message = String::from_utf8_lossy(message.as_bytes()).replace('\n', "\\n");
                    format!("error {statement} \"{message}\"{}", changes_text(changes))
                }
                Record::String { .. } | Record::Frame { .. } => return None,
            })
        });
        let warnings = self
            .warnings
            .iter()
            .map(|warning| format!("warning \"{warning}\""));
        records.chain(warnings).collect()
    }
}

/// How one record of a run differs from another run's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Difference {
    /// The runs did different things at this record, or one of them had ended.
    Record(usize),
    /// A global or field has another value after this record: ours and FTE's bits.
    Value(usize, Place, Option<u32>, Option<u32>),
    /// The runs agree but printed different things.
    Warnings,
}

/// Whether two values that a statement left are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Same {
    Yes,
    No,
    /// Both are a NaN, and not the same one. C does not say which NaN an operation on two of them
    /// gives, so what follows may differ (VM-4.3).
    Nan,
}

/// The record without its changes. A message is text a program may have changed bytes of, so it
/// is read as [`qc_vm::RunError::message`] reads it.
fn event(record: &Record) -> (u8, i32, i32, u16, Option<u32>, Cow<'_, str>) {
    match record {
        Record::Run { function, .. } => (1, *function, 0, 0, None, Cow::Borrowed("")),
        Record::Step(step) => (
            2,
            step.function,
            step.statement,
            step.opcode,
            step.builtin,
            Cow::Borrowed(""),
        ),
        Record::Exit { .. } => (3, 0, 0, 0, None, Cow::Borrowed("")),
        Record::Error {
            function,
            statement,
            message,
            ..
        } => (
            4,
            *function,
            *statement,
            0,
            None,
            String::from_utf8_lossy(message.as_bytes()),
        ),
        Record::String { .. } | Record::Frame { .. } => (5, 0, 0, 0, None, Cow::Borrowed("")),
    }
}

/// The values a run has changed so far.
#[derive(Debug, Default)]
struct Values(BTreeMap<(Option<u32>, u32), u32>);

impl Values {
    /// Applies the changes of `record` and gives the places of them.
    fn apply(&mut self, record: &Record) -> Vec<(Option<u32>, u32)> {
        let Some(changes) = record.changes() else {
            return Vec::new();
        };
        let globals = changes.globals().iter().map(|c| ((None, c.slot), c.bits));
        let fields = changes
            .fields()
            .iter()
            .map(|c| ((Some(c.edict), c.field), c.bits));
        globals
            .chain(fields)
            .map(|(place, bits)| {
                self.0.insert(place, bits);
                place
            })
            .collect()
    }
}

/// Whether the record is a statement that makes a whole number of a float.
fn converts(record: &Record) -> bool {
    let Record::Step(step) = record else {
        return false;
    };
    matches!(
        Op::from_number(step.opcode.into()),
        Some(
            Op::BitandF
                | Op::BitorF
                | Op::BitandIf
                | Op::BitorIf
                | Op::BitandFi
                | Op::BitorFi
                | Op::BitsetstoreF
                | Op::BitsetstorepF
                | Op::BitclrstoreF
                | Op::BitclrstorepF
                | Op::StoreFi
                | Op::StorepFi
                | Op::StorepC
                | Op::AddSf
                | Op::LoadpFtoi
                | Op::ConvFtoi
                | Op::ConvFu
                | Op::ConvFi64
                | Op::ConvDi64
                | Op::ConvFu64
                | Op::ConvDu64
        )
    )
}

/// Whether `a` and `b` are the same value; `None` is one that has not changed.
fn same(a: Option<u32>, b: Option<u32>) -> Same {
    let nan = |bits: Option<u32>| bits.is_none_or(|bits| f32::from_bits(bits).is_nan());
    if a == b {
        Same::Yes
    } else if nan(a) && nan(b) {
        Same::Nan
    } else {
        Same::No
    }
}

impl Outcome {
    /// The first difference between this run and `other`'s, FTE's; `None` when there is none, or
    /// none before the runs have different NaNs. A float that no whole number is near becomes
    /// what the processor says, and ours what an x86-64 one does (FTEVM-7.1), so on another host
    /// the runs may part there as well.
    #[must_use]
    pub fn differs(&self, other: &Self) -> Option<Difference> {
        let (ours, theirs) = (&self.trace.records, &other.trace.records);
        let (mut our_values, mut their_values) = (Values::default(), Values::default());
        for index in 0..ours.len().max(theirs.len()) {
            let (Some(a), Some(b)) = (ours.get(index), theirs.get(index)) else {
                return Some(Difference::Record(index));
            };
            if event(a) != event(b) {
                return Some(Difference::Record(index));
            }
            let mut places = our_values.apply(a);
            places.extend(their_values.apply(b));
            let statement = b;
            for place in places {
                let (a, b) = (our_values.0.get(&place), their_values.0.get(&place));
                match same(a.copied(), b.copied()) {
                    Same::Yes => {}
                    Same::Nan => return None,
                    Same::No if cfg!(not(target_arch = "x86_64")) && converts(statement) => {
                        return None;
                    }
                    Same::No => {
                        let (entity, slot) = place;
                        let place =
                            entity.map_or(Place::Global(slot), |entity| Place::Field(entity, slot));
                        return Some(Difference::Value(index, place, a.copied(), b.copied()));
                    }
                }
            }
        }
        (self.warnings != other.warnings).then_some(Difference::Warnings)
    }
}
