// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/qcc.c, PrintFunction, PR_PrintStatement, PR_GlobalString, PR_GlobalStringNoContents, PR_ValueString, PR_String, PR_DefForFieldOfs

//! `qcc -asm NAME...`: the statements of each named function, as id's `PrintFunction` prints
//! them after compiling (QC-25.8). Each operand is named by the definition `pr_global_defs`
//! holds at its offset, the last one made there, and an initialised one that is no function
//! by its value.

use qc_progs::opcode::Opcode;
use qc_progs::{Op, ProgsFile, Statement};
use qc_types::Etype;

use crate::Compiled;
use crate::program::{Def, RESERVED_OFS};

/// The width `PR_GlobalString` pads an operand to, before the space after it.
const OPERAND_WIDTH: usize = 16;
/// The width `PR_PrintStatement` pads an opcode's name to.
const OPNAME_WIDTH: usize = 10;
/// `PR_String`'s `static char buf[80]`: it stops two bytes before its end.
const STRING_BUFFER: usize = 80;
/// `PR_String` cuts the text with `...` once it has written more than this many bytes.
const STRING_CUT: usize = 60;

/// One definition `pr_global_defs` holds: its name, type and whether it was initialised.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AsmDef {
    name: String,
    etype: Option<Etype>,
    initialized: bool,
}

/// `pr_global_defs`, and the field definitions in the order of `pr.def_head` that
/// `PR_DefForFieldOfs` searches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AsmDefs {
    globals: Vec<Option<AsmDef>>,
    fields: Vec<(u32, String)>,
}

/// Why `-asm` stops the build (`Error`, which exits before the progs is written).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AsmError {
    /// `Error ("No function names \"%s\"", name)`.
    NoFunction(String),
    /// `Error ("PR_DefForFieldOfs: couldn't find %i",ofs)`.
    NoField(i32),
}

impl core::fmt::Display for AsmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoFunction(name) => write!(f, "No function names \"{name}\""),
            Self::NoField(ofs) => write!(f, "PR_DefForFieldOfs: couldn't find {ofs}"),
        }
    }
}

impl core::error::Error for AsmError {}

impl AsmDefs {
    /// The table of `defs`, in the order they were made: each takes its offset, as `PR_GetDef`
    /// and `PR_ParseImmediate` set `pr_global_defs[ofs]`, so a vector's `_x` replaces it; the
    /// reserved offsets hold `def_void`, named `temp`.
    pub(crate) fn of(defs: &[Def], words: usize) -> Self {
        let reserved = AsmDef {
            name: "temp".to_owned(),
            etype: Some(Etype::Void),
            initialized: false,
        };
        let mut globals = vec![None; words];
        for slot in globals.iter_mut().take(RESERVED_OFS) {
            *slot = Some(reserved.clone());
        }
        let mut fields = Vec::new();
        for def in defs {
            let etype = def.ty.etype();
            if etype == Etype::Field {
                fields.push((def.ofs, def.name.clone()));
            }
            let Some(slot) = usize::try_from(def.ofs)
                .ok()
                .and_then(|at| globals.get_mut(at))
            else {
                continue;
            };
            *slot = Some(AsmDef {
                name: def.name.clone(),
                etype: Some(etype),
                initialized: def.initialized,
            });
        }
        Self { globals, fields }
    }
}

impl Compiled {
    /// `PrintFunction(name)`: "Statements for NAME:" and a line for each of its statements,
    /// its `DONE` the last.
    ///
    /// # Errors
    ///
    /// [`AsmError`] when no function has the name, or a field constant names no field.
    pub fn print_function(&self, name: &str) -> Result<String, AsmError> {
        let progs = &self.progs;
        let function = progs
            .functions
            .iter()
            .find(|f| string_of(progs, f.s_name).is_some_and(|text| text == name.as_bytes()))
            .ok_or_else(|| AsmError::NoFunction(name.to_owned()))?;
        let mut out = format!("Statements for {name}:\n");
        let first = usize::try_from(function.first_statement).unwrap_or(usize::MAX);
        for (at, statement) in progs.statements.iter().enumerate().skip(first) {
            out.push_str(&self.print_statement(at, statement)?);
            if statement.op == 0 {
                break;
            }
        }
        Ok(out)
    }

    /// `PR_PrintStatement(s)`: the statement's number, line and opcode, then its operands. The
    /// line is the `.lno`'s (QC-27.19), where id prints `statement_linenums`, the lexer's line
    /// when the statement was made (QC-25.8).
    fn print_statement(&self, at: usize, s: &Statement) -> Result<String, AsmError> {
        let line = self.lno.lines.get(at).copied().unwrap_or(0);
        let op = Opcode::from_number(s.op);
        // An opcode FTEQCC adds has the name in its own `pr_opcodes[]`.
        let added = Op::from_number(s.op).map_or("", Op::name);
        let name = op.map_or(added, Opcode::qcc_name);
        let mut out = format!("{at:4} : {line:4} : {name:<OPNAME_WIDTH$} ");
        match op {
            Some(Opcode::If | Opcode::IfNot) => {
                out.push_str(&self.global_string(s.a)?);
                out.push_str("branch ");
                out.push_str(&s.b.to_string());
            }
            Some(Opcode::Goto) => {
                out.push_str("branch ");
                out.push_str(&s.a.to_string());
            }
            // `(unsigned)(s->op - OP_STORE_F) < 6`: the six stores to a global.
            Some(
                Opcode::StoreF
                | Opcode::StoreV
                | Opcode::StoreS
                | Opcode::StoreEnt
                | Opcode::StoreFld
                | Opcode::StoreFnc,
            ) => {
                out.push_str(&self.global_string(s.a)?);
                out.push_str(&self.no_contents(s.b));
            }
            _ => {
                if s.a != 0 {
                    out.push_str(&self.global_string(s.a)?);
                }
                if s.b != 0 {
                    out.push_str(&self.global_string(s.b)?);
                }
                if s.c != 0 {
                    out.push_str(&self.no_contents(s.c));
                }
            }
        }
        out.push('\n');
        Ok(out)
    }

    /// The definition `pr_global_defs` holds at `ofs`.
    fn def_at(&self, ofs: i32) -> Option<&AsmDef> {
        usize::try_from(ofs)
            .ok()
            .and_then(|at| self.asm_defs.globals.get(at))
            .and_then(Option::as_ref)
    }

    /// `PR_GlobalStringNoContents(ofs)`: `ofs(NAME)`, `ofs(???)` with no definition, padded.
    fn no_contents(&self, ofs: i32) -> String {
        let name = self.def_at(ofs).map_or("???", |def| def.name.as_str());
        pad(format!("{ofs}({name})"))
    }

    /// `PR_GlobalString(ofs)`: an initialised definition that is no function by its value.
    fn global_string(&self, ofs: i32) -> Result<String, AsmError> {
        let Some(def) = self.def_at(ofs) else {
            return Ok(self.no_contents(ofs));
        };
        if def.initialized && def.etype != Some(Etype::Function) {
            let value = self.value_string(def.etype, ofs)?;
            return Ok(pad(format!("{ofs}({value})")));
        }
        Ok(pad(format!("{ofs}({})", def.name)))
    }

    /// `PR_ValueString(type, &pr_globals[ofs])`.
    fn value_string(&self, etype: Option<Etype>, ofs: i32) -> Result<String, AsmError> {
        let progs = &self.progs;
        let word_at = |at: i64| -> u32 {
            usize::try_from(at)
                .ok()
                .and_then(|at| progs.globals.get(at))
                .map_or(0, |slot| slot.bits())
        };
        let word = |n: i64| word_at(i64::from(ofs).saturating_add(n));
        let float = |n: i64| f32::from_bits(word(n));
        let int = |n: i64| i32::from_ne_bytes(word(n).to_ne_bytes());
        Ok(match etype {
            Some(Etype::String) => quoted(progs, int(0)),
            Some(Etype::Entity) => format!("entity {}", int(0)),
            Some(Etype::Function) => {
                let name = usize::try_from(int(0))
                    .ok()
                    .and_then(|at| progs.functions.get(at))
                    .and_then(|f| string_of(progs, f.s_name))
                    .unwrap_or_default();
                format!("{}()", qs_bytes::latin1(name))
            }
            Some(Etype::Field) => {
                let target = int(0);
                let name = self
                    .asm_defs
                    .fields
                    .iter()
                    .find(|(at, _)| {
                        i32::from_ne_bytes(word_at(i64::from(*at)).to_ne_bytes()) == target
                    })
                    .map(|(_, name)| name.clone())
                    .ok_or(AsmError::NoField(target))?;
                format!(".{name}")
            }
            Some(Etype::Void) => "void".to_owned(),
            Some(Etype::Float) => fixed(float(0)),
            Some(Etype::Vector) => {
                format!(
                    "'{} {} {}'",
                    fixed(float(0)),
                    fixed(float(1)),
                    fixed(float(2))
                )
            }
            Some(Etype::Pointer) => "pointer".to_owned(),
            None => "bad type".to_owned(),
        })
    }
}

/// `sprintf ("%5.1f", value)` as glibc prints it: a NaN as `nan`, `-nan` with its sign set
/// (Apple's C library prints no sign), right-aligned in five characters.
pub(crate) fn fixed(value: f32) -> String {
    if value.is_nan() {
        let nan = if value.is_sign_negative() {
            "-nan"
        } else {
            "nan"
        };
        return format!("{nan:>5}");
    }
    format!("{value:5.1}")
}

/// `strcat` of spaces to 16 bytes, then one more: a name's or a string's byte is one
/// character, Latin-1, so the characters are counted.
fn pad(mut line: String) -> String {
    let width = line.chars().count();
    for _ in width..OPERAND_WIDTH {
        line.push(' ');
    }
    line.push(' ');
    line
}

/// `PR_String(strings + ofs)`: the text quoted, a line feed and a quote escaped, cut with
/// `...` once past 60 bytes and stopped two bytes before its buffer's end.
fn quoted(progs: &ProgsFile, ofs: i32) -> String {
    let text = string_of(progs, ofs).unwrap_or_default();
    let mut out: Vec<u8> = vec![b'"'];
    for &byte in text {
        if out.len() == STRING_BUFFER.saturating_sub(2) {
            break;
        }
        match byte {
            b'\n' => out.extend_from_slice(b"\\n"),
            b'"' => out.extend_from_slice(b"\\\""),
            other => out.push(other),
        }
        if out.len() > STRING_CUT {
            out.extend_from_slice(b"...");
            break;
        }
    }
    out.push(b'"');
    qs_bytes::latin1(&out)
}

/// The string at `ofs` of the program's string table, up to its NUL.
fn string_of(progs: &ProgsFile, ofs: i32) -> Option<&[u8]> {
    let tail = progs.strings.get(usize::try_from(ofs).ok()?..)?;
    Some(tail.split(|&b| b == 0).next().unwrap_or_default())
}
