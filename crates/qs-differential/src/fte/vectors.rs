// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The vectors of `docs/spec/vectors/fte-vm/`, whose README says what each line means: small
//! programs with what FTE's virtual machine did, which the FTE oracle recorded.

use std::fmt;

use qc_progs::{Format, Function, Op, Statement};
use qc_types::{Etype, Slot};
use qc_vm::ServerState;

use super::{ENTITY_FIELDS, InitValue, Place, Program, Tables};

/// The folder of the vectors, from the repository's root.
pub const VECTORS: &str = "docs/spec/vectors/fte-vm";

/// The global slots of a vector that does not say how many.
const DEFAULT_GLOBALS: usize = 128;

/// The entities of a vector that does not say how many.
const DEFAULT_EDICTS: u32 = 3;

/// One vector: a program and what running it does.
#[derive(Clone, Debug)]
pub struct Vector {
    /// Its name.
    pub name: String,
    /// The statements it pins.
    pub spec: Vec<String>,
    /// The program, once for each format it runs in.
    pub programs: Vec<Program>,
    /// The lines of [`super::Outcome::lines`].
    pub expect: Vec<String>,
}

/// A line of a vector file that says nothing the README describes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed {
    /// The line's number, from 1.
    pub line: usize,
    /// The line.
    pub text: String,
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: malformed: {}", self.line, self.text)
    }
}

impl std::error::Error for Malformed {}

/// What the indented lines after a key are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    None,
    Functions,
    Code,
    Expect,
}

/// A vector being read.
#[derive(Debug)]
struct Draft {
    name: String,
    spec: Vec<String>,
    formats: Vec<Format>,
    tables: Tables,
    globals: Vec<Slot>,
    edicts: u32,
    server: ServerState,
    entry: i32,
    initial: Vec<(Place, InitValue)>,
    functions: Vec<Function>,
    code: Vec<Statement>,
    expect: Vec<String>,
}

impl Draft {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            spec: Vec::new(),
            formats: vec![Format::Fte16, Format::Fte32],
            tables: Tables::new(),
            globals: vec![Slot::ZERO; DEFAULT_GLOBALS],
            edicts: DEFAULT_EDICTS,
            server: ServerState::Active,
            entry: 1,
            initial: Vec::new(),
            functions: vec![
                Function::default(),
                Function {
                    first_statement: 1,
                    ..Function::default()
                },
            ],
            code: vec![Statement::default()],
            expect: Vec::new(),
        }
    }

    fn finish(self) -> Vector {
        let programs = self
            .formats
            .iter()
            .map(|format| Program {
                file: self.tables.clone().program(
                    *format,
                    self.code
                        .iter()
                        .map(|st| operands_in(*format, *st))
                        .collect(),
                    self.functions.clone(),
                    self.globals.clone(),
                ),
                edicts: self.edicts,
                server: self.server,
                entry: self.entry,
                initial: self.initial.clone(),
            })
            .collect();
        Vector {
            name: self.name,
            spec: self.spec,
            programs,
            expect: self.expect,
        }
    }

    /// `<key>: <value>`; gives the block the next indented lines are in.
    fn key(&mut self, key: &str, value: &str) -> Option<Block> {
        match key {
            "spec" => self.spec = value.split(',').map(|id| id.trim().to_owned()).collect(),
            "format" => {
                self.formats = vec![match value {
                    "6" => Format::V6,
                    "16" => Format::Fte16,
                    "32" => Format::Fte32,
                    "uhexen2" => Format::Uhexen2,
                    _ => return None,
                }];
            }
            "numglobals" => self.globals = vec![Slot::ZERO; value.parse().ok()?],
            "edicts" => self.edicts = value.parse().ok()?,
            "entry" => self.entry = value.parse().ok()?,
            "server" => {
                self.server = match value {
                    "loading" => ServerState::Loading,
                    _ => return None,
                }
            }
            "strings" => {
                for text in quoted(value)? {
                    self.tables.string(&text);
                }
            }
            "defs" => {
                for word in value.split_whitespace() {
                    let (slot, typed) = word.split_once('=')?;
                    let (kind, name) = typed.split_once(':')?;
                    let kind = etype(kind)?;
                    self.tables
                        .global(kind, slot.parse().ok()?, name.as_bytes());
                }
            }
            "field-defs" => {
                for word in value.split_whitespace() {
                    let (field, name) = word.split_once('=')?;
                    self.tables.field(field.parse().ok()?, name.as_bytes());
                }
            }
            "globals" => {
                for word in value.split_whitespace() {
                    let (slot, value) = word.split_once('=')?;
                    self.global(slot.parse().ok()?, value)?;
                }
            }
            "fields" => {
                for word in value.split_whitespace() {
                    let (place, value) = word.split_once('=')?;
                    let (entity, field) = place.strip_prefix('e')?.split_once('.')?;
                    let (entity, field) = (entity.parse().ok()?, field.parse().ok()?);
                    if field >= ENTITY_FIELDS {
                        return None;
                    }
                    for (at, value) in (field..).zip(values(value)?) {
                        self.initial.push((Place::Field(entity, at), value));
                    }
                }
            }
            "functions" => return Some(Block::Functions),
            "code" => return Some(Block::Code),
            "expect" => return Some(Block::Expect),
            _ => return None,
        }
        Some(Block::None)
    }

    /// A global's first value: in the file, where the loader sees it, unless it depends on where
    /// the program's memory is.
    fn global(&mut self, slot: u32, value: &str) -> Option<()> {
        for (at, value) in (slot..).zip(values(value)?) {
            let cell = self.globals.get_mut(usize::try_from(at).ok()?)?;
            match value {
                InitValue::Bits(bits) => *cell = Slot::from_bits(bits),
                InitValue::Entity(_) | InitValue::Global(_) | InitValue::Field(..) => {
                    self.initial.push((Place::Global(at), value));
                }
            }
        }
        Some(())
    }

    /// `<n>: first=<s> parm_start=<p> locals=<l> parms=<size>,... name=<name>`, or
    /// `<n>: builtin=<number>`.
    fn function(&mut self, line: &str) -> Option<()> {
        let (number, words) = line.split_once(':')?;
        let mut function = Function::default();
        for word in words.split_whitespace() {
            let (key, value) = word.split_once('=')?;
            match key {
                "first" => function.first_statement = value.parse().ok()?,
                "builtin" => {
                    function.first_statement = value.parse::<i32>().ok()?.checked_neg()?;
                }
                "parm_start" => function.parm_start = value.parse().ok()?,
                "locals" => function.locals = value.parse().ok()?,
                "name" => function.s_name = self.tables.string(value.as_bytes()),
                "parms" => {
                    for (cell, size) in function.parm_size.iter_mut().zip(value.split(',')) {
                        *cell = size.parse().ok()?;
                        function.numparms = function.numparms.saturating_add(1);
                    }
                }
                _ => return None,
            }
        }
        let number: usize = number.trim().parse().ok()?;
        if number >= self.functions.len() {
            self.functions
                .resize(number.checked_add(1)?, Function::default());
        }
        *self.functions.get_mut(number)? = function;
        Some(())
    }

    /// `<OP> <a> <b> <c>`, the opcode by name or number.
    fn statement(&mut self, line: &str) -> Option<()> {
        let mut words = line.split_whitespace();
        let name = words.next()?;
        let op = match name.parse() {
            Ok(number) => number,
            Err(_) => Op::ALL
                .into_iter()
                .find(|op| op.name() == name)?
                .statement_number()
                .into(),
        };
        let mut operands = [0; 3];
        for (operand, word) in operands.iter_mut().zip(words.by_ref()) {
            *operand = word.parse().ok()?;
        }
        if words.next().is_some() {
            return None;
        }
        let [a, b, c] = operands;
        self.code.push(Statement { op, a, b, c });
        Some(())
    }
}

/// The statement as `format` has it: a file of 16-bit operands has a jump back, -2, as 65534.
fn operands_in(format: Format, statement: Statement) -> Statement {
    let word = |operand: i32| match (format, i16::try_from(operand)) {
        (Format::V6 | Format::Fte16 | Format::Uhexen2, Ok(short)) => short.cast_unsigned().into(),
        (Format::Fte32, _) | (_, Err(_)) => operand,
    };
    Statement {
        op: statement.op,
        a: word(statement.a),
        b: word(statement.b),
        c: word(statement.c),
    }
}

/// The type a definition names.
fn etype(name: &str) -> Option<Etype> {
    Some(match name {
        "float" => Etype::Float,
        "vector" => Etype::Vector,
        "string" => Etype::String,
        "entity" => Etype::Entity,
        "pointer" => Etype::Pointer,
        _ => return None,
    })
}

/// The slots of one value: `1.5`, `nan`, `inf`, `i5`, `0x3f800000`, `e1`, `p1.105`, `g100`, and of
/// two slots `l5` and `d1.5`.
fn values(text: &str) -> Option<Vec<InitValue>> {
    let two = |bits: u64| {
        let [low, high] = super::words(bits);
        vec![InitValue::Bits(low), InitValue::Bits(high)]
    };
    let one = |bits: u32| vec![InitValue::Bits(bits)];
    if text == "nan" || text == "inf" {
        return text.parse::<f32>().ok().map(|value| one(value.to_bits()));
    }
    if let Some(hex) = text.strip_prefix("0x") {
        return u32::from_str_radix(hex, 16).ok().map(one);
    }
    Some(match text.split_at_checked(1)? {
        ("i", rest) => one(rest.parse::<i32>().ok()?.cast_unsigned()),
        ("l", rest) => two(rest.parse::<i64>().ok()?.cast_unsigned()),
        ("d", rest) => two(rest.parse::<f64>().ok()?.to_bits()),
        ("e", rest) => vec![InitValue::Entity(rest.parse().ok()?)],
        ("g", rest) => vec![InitValue::Global(rest.parse().ok()?)],
        ("p", rest) => {
            let (entity, field) = rest.split_once('.')?;
            vec![InitValue::Field(entity.parse().ok()?, field.parse().ok()?)]
        }
        _ => one(text.parse::<f32>().ok()?.to_bits()),
    })
}

/// The quoted strings of a line, `\xNN` a byte.
fn quoted(line: &str) -> Option<Vec<Vec<u8>>> {
    let mut strings = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        let (text, after) = rest.strip_prefix('"')?.split_once('"')?;
        let mut bytes = Vec::new();
        for (index, part) in text.split("\\x").enumerate() {
            let part = if index == 0 {
                part
            } else {
                let (hex, part) = part.split_at_checked(2)?;
                bytes.push(u8::from_str_radix(hex, 16).ok()?);
                part
            };
            bytes.extend(part.as_bytes());
        }
        strings.push(bytes);
        rest = after.trim_start();
    }
    Some(strings)
}

/// The vectors of a file.
///
/// # Errors
///
/// [`Malformed`] at the first line the README does not describe.
pub fn parse(text: &str) -> Result<Vec<Vector>, Malformed> {
    let mut vectors = Vec::new();
    let mut draft: Option<Draft> = None;
    let mut block = Block::None;
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix("== ") {
            vectors.extend(draft.replace(Draft::new(name)).map(Draft::finish));
            block = Block::None;
            continue;
        }
        let read = draft.as_mut().and_then(|draft| {
            if let Some(line) = line.strip_prefix("  ") {
                match block {
                    Block::None => None,
                    Block::Functions => draft.function(line),
                    Block::Code => draft.statement(line),
                    Block::Expect => {
                        draft.expect.push(line.to_owned());
                        Some(())
                    }
                }
            } else {
                let (key, value) = line.split_once(':')?;
                block = draft.key(key, value.trim())?;
                Some(())
            }
        });
        if read.is_none() {
            return Err(Malformed {
                line: index.saturating_add(1),
                text: line.to_owned(),
            });
        }
    }
    vectors.extend(draft.map(Draft::finish));
    Ok(vectors)
}

/// The text of a file with the `expect:` lines of each vector replaced by `expect`'s, one for each
/// vector in order.
#[must_use]
pub fn record(text: &str, expect: &[Vec<String>]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut expect = expect.iter();
    let mut replaced = false;
    for line in text.lines() {
        if replaced && line.starts_with("  ") {
            continue;
        }
        replaced = line == "expect:";
        lines.push(line.to_owned());
        if replaced {
            lines.extend(
                expect
                    .next()
                    .into_iter()
                    .flatten()
                    .map(|line| format!("  {line}")),
            );
        }
    }
    lines.push(String::new());
    lines.join("\n")
}
