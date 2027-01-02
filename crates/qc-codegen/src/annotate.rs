// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_WriteGUIAsmFunction, QCC_VarAtOffset

//! FTEQCC's `annotate` (FTEF-21.47): as the program is written, a `code:` line for each
//! statement of each function, its opcode and operands, which FTEQCC's editor shows beside the
//! source.

use std::collections::HashMap;
use std::fmt::Write as _;

use qc_progs::{Op, ProgsFile, Statement};
use qc_sema::{DefId, ModuleIndex, OperandPrint, OperandShape, ThirdOperand, c_g};

use crate::program::{Def, OFS_PARM0, OFS_RETURN, RESERVED_OFS};

/// The words of a parameter's slot, `OFS_PARM1 - OFS_PARM0`.
const PARM_WORDS: u32 = 3;

/// `ev_string` to `ev_double`, the type numbers `QCC_VarAtOffset` prints an immediate by.
const EV_STRING: u16 = 1;
const EV_FLOAT: u16 = 2;
const EV_VECTOR: u16 = 3;
const EV_ENTITY: u16 = 4;
const EV_FIELD: u16 = 5;
const EV_FUNCTION: u16 = 6;
const EV_INTEGER: u16 = 8;
const EV_UINT: u16 = 9;
const EV_INT64: u16 = 10;
const EV_UINT64: u16 = 11;
const EV_DOUBLE: u16 = 12;

/// A float's exponent bits: one with none, and not 0, is denormal and printed by its bits.
const FLOAT_EXPONENT: u32 = 0x7f80_0000;

/// The bits of the low word under a 64-bit value's high word.
const WORD_BITS: u32 = 32;

/// `char message[1024]`, less the closing quote and terminator `QCC_VarAtOffset` keeps room
/// for: a string immediate is cut once this many bytes are written.
const STRING_ROOM: usize = 1021;

/// What `annotate` reads of a compiled program.
pub(crate) struct Annotation<'a> {
    /// The program as written.
    pub(crate) progs: &'a ProgsFile,
    /// Its statements before their operands are wrapped to the format's.
    pub(crate) statements: &'a [Statement],
    /// The definitions, laid out.
    pub(crate) defs: &'a [Def],
    /// The module.
    pub(crate) index: &'a ModuleIndex,
    /// Each statement's source line, the line map's.
    pub(crate) lines: &'a [i32],
    /// `currentsourcefile`, printed before each statement when not 0.
    pub(crate) source_file: u32,
}

impl Annotation<'_> {
    /// `QCC_PR_FinaliseFunctions`' `QCC_WriteGUIAsmFunction` of each function with a body, in
    /// the order of their records: a `code:` line for each of its statements, from its first
    /// to the next function's.
    pub(crate) fn functions(&self) -> String {
        let progs = self.progs;
        let owners = self.owners();
        let mut firsts: Vec<usize> = progs
            .functions
            .iter()
            .filter_map(|f| usize::try_from(f.first_statement).ok().filter(|&at| at > 0))
            .collect();
        firsts.sort_unstable();
        let mut text = String::new();
        for (record, function) in progs.functions.iter().enumerate() {
            let Some(first) = usize::try_from(function.first_statement)
                .ok()
                .filter(|&at| at > 0)
            else {
                continue;
            };
            let end = firsts
                .iter()
                .find(|&&next| next > first)
                .copied()
                .unwrap_or(self.statements.len());
            let owner = owners.get(&record).copied();
            for at in first..end {
                self.statement(&mut text, (record, owner), at);
            }
        }
        text
    }

    /// The definition each function record is the body of, by the record number its global
    /// holds.
    fn owners(&self) -> HashMap<usize, DefId> {
        let mut owners = HashMap::new();
        for def in self.defs {
            let Some(id) = def.id else {
                continue;
            };
            if def.ty.etype() != qc_types::Etype::Function {
                continue;
            }
            if let Some(record) = self
                .word(def.ofs)
                .and_then(|bits| usize::try_from(bits).ok())
                .filter(|&record| record > 0)
            {
                owners.entry(record).or_insert(id);
            }
        }
        owners
    }

    /// The global word at `ofs`.
    fn word(&self, ofs: u32) -> Option<u32> {
        let at = usize::try_from(ofs).ok()?;
        self.progs.globals.get(at).map(|slot| slot.bits())
    }

    /// `QCC_WriteGUIAsmFunction`'s line for statement `at` of function `record`, whose
    /// definition is `owner`: `code: FILE:LINE: ` and, unless `currentsourcefile` is 0, its
    /// number and a colon; the opcode's name and the operands its row prints.
    fn statement(&self, text: &mut String, (record, owner): (usize, Option<DefId>), at: usize) {
        let progs = self.progs;
        let Some(statement) = self.statements.get(at) else {
            return;
        };
        let op = op_of(statement);
        let mut line = op.map_or_else(String::new, |op| op.name().to_owned());
        if let Some(shape) = op.and_then(OperandShape::of) {
            self.operands(&mut line, shape, statement, (record, owner));
        }
        let function = progs.functions.get(record);
        let file = function.map_or_else(String::new, |f| self.string(f.s_file));
        let source_line = self.lines.get(at).copied().unwrap_or(0);
        let number = if self.source_file == 0 {
            String::new()
        } else {
            format!("{}:", self.source_file)
        };
        let _infallible = writeln!(text, "code: {file}:{source_line}: {number}{line};");
    }

    /// The operands `shape` prints of `statement`: a, then b, then c when its type is not
    /// `void` and its row is a left-associative one's or the statement sets it; or, with no b,
    /// c; or, with no a, c alone.
    fn operands(
        &self,
        line: &mut String,
        shape: OperandShape,
        statement: &Statement,
        function: (usize, Option<DefId>),
    ) {
        let [a, b, c] = shape.operands;
        let print = |kind: OperandPrint, value: i32| match kind {
            OperandPrint::Offset => value.to_string(),
            OperandPrint::Absent | OperandPrint::Named => self.var_at_offset(value, function),
        };
        let present = |kind: OperandPrint| kind != OperandPrint::Absent;
        if !present(a) {
            if present(c) {
                let _infallible = write!(line, "  {}", print(c, statement.c));
            }
            return;
        }
        let _infallible = write!(line, "  {}", print(a, statement.a));
        if present(b) {
            let _infallible = write!(line, ",  {}", print(b, statement.b));
            let third = match shape.third {
                ThirdOperand::Always => true,
                ThirdOperand::WhenSet => statement.c != 0,
            };
            if present(c) && third {
                let _infallible = write!(line, ",  {}", print(c, statement.c));
            }
        } else if present(c) {
            let _infallible = write!(line, ",  {}", print(c, statement.c));
        }
    }

    /// `QCC_VarAtOffset`: the operand at global `ofs` of a statement of `function`: the return
    /// value and the parameters by FTEQCC's names, `return` and `parmN`; a definition of the
    /// function or a global by its name, `+N` after it for a word past its first; an immediate
    /// by its value; a temporary as `temp_N`, numbered from the function's first; else
    /// `offset_N`.
    fn var_at_offset(&self, ofs: i32, (record, owner): (usize, Option<DefId>)) -> String {
        let Ok(word) = u32::try_from(ofs) else {
            return format!("offset_{ofs}");
        };
        let reserved = u32::try_from(RESERVED_OFS).unwrap_or(u32::MAX);
        if (OFS_RETURN..OFS_PARM0).contains(&word) {
            return named("return", word.wrapping_sub(OFS_RETURN));
        }
        if (OFS_PARM0..reserved).contains(&word) {
            let from = word.wrapping_sub(OFS_PARM0);
            let parm = from.checked_div(PARM_WORDS).unwrap_or_default();
            let part = from.checked_rem(PARM_WORDS).unwrap_or_default();
            return named(&format!("parm{parm}"), part);
        }
        let held = |def: &&Def| {
            let words = def
                .element_words(self.index)
                .saturating_mul(def.count.unwrap_or(1).max(1));
            (def.scope.is_none() || def.scope == owner)
                && def.ofs <= word
                && word < def.ofs.saturating_add(words)
        };
        let found = self
            .defs
            .iter()
            .filter(held)
            .find(|def| def.ofs == word)
            .or_else(|| self.defs.iter().find(held));
        match found {
            Some(def) if def.name == "IMMEDIATE" => self.immediate(def, word),
            Some(def) => named(&def.name, word.wrapping_sub(def.ofs)),
            None if word >= reserved => self.temporary(word, record),
            None => format!("offset_{word}"),
        }
    }

    /// `temp_N` for a word no definition holds, N from the lowest such word function
    /// `record`'s statements read or write: FTEQCC's temporaries are laid out after the blocks
    /// of locals (FTE-21.8).
    fn temporary(&self, word: u32, record: usize) -> String {
        let first = self
            .progs
            .functions
            .get(record)
            .and_then(|f| usize::try_from(f.first_statement).ok())
            .unwrap_or_default();
        let reserved = u32::try_from(RESERVED_OFS).unwrap_or(u32::MAX);
        let statements = self.statements.get(first..).unwrap_or_default();
        let mut operands = Vec::new();
        for statement in statements {
            operands.extend(globals_of(statement));
            if statement.op == 0 {
                break;
            }
        }
        let lowest = operands
            .into_iter()
            .filter(|&o| o >= reserved && !self.is_held(o))
            .min()
            .unwrap_or(word);
        format!("temp_{}", word.saturating_sub(lowest))
    }

    /// Whether a definition holds word `ofs`.
    fn is_held(&self, ofs: u32) -> bool {
        self.defs.iter().any(|def| {
            def.ofs <= ofs && ofs < def.ofs.saturating_add(def.element_words(self.index).max(1))
        })
    }

    /// An immediate's value at `word` of `def`, by its type: a string quoted, with `\n`, `\t`,
    /// `\r`, `"` and `'` escaped; a function by its name when it has one; an integer, field or
    /// unsigned in hexadecimal; a float by `%g`, or `%` and its bits when denormal; a vector in
    /// single quotes; a word past a vector's first as the float it is; any other `IMMEDIATE`.
    fn immediate(&self, def: &Def, word: u32) -> String {
        let bits = self.word(word).unwrap_or_default();
        let int = i32::from_ne_bytes(bits.to_ne_bytes());
        let float = |bits: u32| f32::from_bits(bits);
        let wide = || {
            let high = self.word(word.saturating_add(1)).unwrap_or_default();
            u64::from(bits) | (u64::from(high) << WORD_BITS)
        };
        let number = def.ty.type_number(self.index);
        let number = if word == def.ofs || number != EV_VECTOR {
            number
        } else {
            EV_FLOAT
        };
        match number {
            EV_STRING => quoted(&self.string(int)),
            EV_FUNCTION => {
                let record = usize::try_from(int).ok().filter(|&r| r > 0);
                let name = record
                    .and_then(|r| self.progs.functions.get(r))
                    .map(|f| self.string(f.s_name))
                    .filter(|name| !name.is_empty());
                name.unwrap_or_else(|| int.to_string())
            }
            EV_FIELD | EV_INTEGER => format!("{}i", c_hex(u64::from(bits))),
            EV_UINT => format!("{}u", c_hex(u64::from(bits))),
            EV_INT64 => format!("{}ill", c_hex(wide())),
            EV_UINT64 => format!("{}ull", c_hex(wide())),
            EV_ENTITY => format!("{int}e"),
            EV_FLOAT if bits == 0 || bits & FLOAT_EXPONENT != 0 => {
                format!("{}f", c_g(f64::from(float(bits))))
            }
            EV_FLOAT => format!("%{int}"),
            EV_DOUBLE => format!("{}d", c_g(f64::from_bits(wide()))),
            EV_VECTOR => {
                let part = |n: u32| {
                    let bits = self.word(word.saturating_add(n)).unwrap_or_default();
                    c_g(f64::from(float(bits)))
                };
                format!("'{} {} {}'", part(0), part(1), part(2))
            }
            _ => named("IMMEDIATE", word.wrapping_sub(def.ofs)),
        }
    }

    /// The string at `offset` of the string table.
    fn string(&self, offset: i32) -> String {
        usize::try_from(offset)
            .ok()
            .and_then(|at| self.progs.strings.get(at..))
            .and_then(|rest| rest.split(|&b| b == 0).next())
            .map_or_else(String::new, |text| {
                String::from_utf8_lossy(text).into_owned()
            })
    }
}

/// The opcode of `statement`, `None` for a number past the table.
fn op_of(statement: &Statement) -> Option<Op> {
    usize::try_from(statement.op)
        .ok()
        .and_then(|n| Op::ALL.get(n).copied())
}

/// The globals `statement`'s operands are, a branch's offset being none.
pub(crate) fn globals_of(statement: &Statement) -> impl Iterator<Item = u32> + use<> {
    let words = [statement.a, statement.b, statement.c];
    let shape = op_of(statement).and_then(OperandShape::of);
    shape
        .into_iter()
        .flat_map(move |shape| shape.operands.into_iter().zip(words))
        .filter(|&(kind, _)| kind == OperandPrint::Named)
        .filter_map(|(_, word)| u32::try_from(word).ok())
}

/// `name`, or `name+N` for a word `N` past its first.
fn named(name: &str, past: u32) -> String {
    if past == 0 {
        name.to_owned()
    } else {
        format!("{name}+{past}")
    }
}

/// C's `%#x`: `0` for 0, else `0x` and the hexadecimal digits.
fn c_hex(value: u64) -> String {
    if value == 0 {
        "0".to_owned()
    } else {
        format!("{value:#x}")
    }
}

/// A string immediate as `QCC_VarAtOffset` quotes it.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        if out.len() >= STRING_ROOM {
            break;
        }
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '"' => out.push_str("\\\""),
            '\'' => out.push_str("\\'"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::{c_hex, named, quoted};

    // spec FTEF-21.47: an integer immediate is C's `%#x`, 0 with no prefix
    #[test]
    fn hex_is_cs_alternate_form() {
        assert_eq!(c_hex(0), "0");
        assert_eq!(c_hex(7), "0x7");
        assert_eq!(c_hex(0xffff_ffff), "0xffffffff");
    }

    // spec FTEF-21.47: a word past a definition's first is named `+N` after it
    #[test]
    fn a_later_word_is_named_after_its_definition() {
        assert_eq!(named("v", 0), "v");
        assert_eq!(named("v", 2), "v+2");
    }

    // spec FTEF-21.47: a string immediate is quoted with its line breaks, tabs, carriage
    // returns and quotes escaped, and cut short of `message`'s end
    #[test]
    fn strings_are_quoted_and_escaped() {
        assert_eq!(quoted("a\"b'\n\t\rc"), "\"a\\\"b\\'\\n\\t\\rc\"");
        let long = "x".repeat(2000);
        assert_eq!(quoted(&long).len(), 1022);
    }
}
