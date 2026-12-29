// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_DumpFields, QCC_DumpSymbolNames, QCC_DumpAutoCvars, QCC_DumpLocalisation, QCC_DumpFiles, QCC_DumpPreProcTags, QCC_DumpTags, QCC_DumpOpcodes

//! The files FTEQCC's dump flags write beside the output once the progs is written, each named
//! as the output with a suffix (FTEF-21.41): `dumpfields`' `.fld`, `dumpsymbols`' `.sym`,
//! `dumpautocvars`' `.cfg`, `dumplocalisation`' `.pot`, `dumptags`' `.tags` and
//! `dumpopcodes`' `.op.inc`; and the file lists `dumpfilenames` prints.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use qc_diag::LineIndex;
use qc_diag::Span;
use qc_preproc::{CompilerFlags, FteFlag, qcc_lex_comment};
use qc_progs::{Op, OpcodeTarget, ProgsFile};
use qc_sema::{Db, DefId, DefKind, FileId, Location, ModuleIndex, ModuleInput, ModuleMacro, c_g};
use qc_types::Etype;

use crate::program::{Def, Program};

/// `basictypenames[]`, the name of each basic type by its number.
const BASIC_TYPE_NAMES: [&str; 21] = [
    "void", "string", "float", "vector", "entity", "field", "function", "pointer", "integer",
    "uint", "long", "ulong", "double", "variant", "struct", "union", "accessor", "enum", "typedef",
    "bool", "bitfield",
];

/// The bytes of a word, `sizeof(float)`.
const WORD_BYTES: u32 = 4;

/// The suffixes of a vector's components, which `QCC_DumpSymbolNames` passes over
/// (`def->symbolheader != def`).
const COMPONENTS: [&str; 3] = ["_x", "_y", "_z"];

/// The words of a vector, whose components `QCC_DumpSymbols` lists under it.
const VECTOR_WORDS: u32 = 3;

/// Where a comment line of a `.pot` starts, a line between comments, and the start of the
/// `msgid` and a split between its lines (`QCC_DumpLocalisation`).
const POT_COMMENT: &[u8] = b"#. ";
const POT_COMMENT_BREAK: &[u8] = b"\n#. ";
const POT_MSGID: &[u8] = b"msgid \"";
const POT_MSGID_BREAK: &[u8] = b"\\n\"\n\"";

/// The room `QCC_DumpLocalisation` leaves at the end of its line buffer: a comment stops
/// `countof(line)-10` bytes in, a string `countof(line)-5`, and a string splits at a line feed
/// only before the first.
const POT_COMMENT_ROOM: usize = 10;
const POT_STRING_ROOM: usize = 5;

/// The bits of the high word of a 64-bit value, and `Hash_Key`'s shifts.
const WORD_BITS: u32 = 32;
const HASH_SHIFT_LEFT: u32 = 3;
const HASH_SHIFT_RIGHT: u32 = 28;

/// A file a dump flag writes beside the output (FTEF-21.41).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DumpFile {
    /// `dumpfields`: each field record, `QCC_DumpFields`.
    Fields,
    /// `dumpsymbols`: each global symbol, `QCC_DumpSymbolNames`.
    Symbols,
    /// `dumpautocvars`: a `set` of each autocvar's default, `QCC_DumpAutoCvars`.
    AutoCvars,
    /// `dumplocalisation`: a gettext template of the translated strings,
    /// `QCC_DumpLocalisation`.
    Localisation,
    /// `dumptags`: vi's tags of the macros, types and definitions, `QCC_DumpTags`.
    Tags,
    /// `dumpopcodes`: a C enum of the opcodes, those the target lacks commented out,
    /// `QCC_DumpOpcodes`.
    Opcodes,
}

/// A file a dump flag writes, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// Which it is.
    pub file: DumpFile,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

impl DumpFile {
    /// What `snprintf(line, sizeof(line), "%s.SUFFIX", outputname)` adds to the output's name.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Fields => "fld",
            Self::Symbols => "sym",
            Self::AutoCvars => "cfg",
            Self::Localisation => "pot",
            Self::Tags => "tags",
            Self::Opcodes => "op.inc",
        }
    }

    /// Where it is written beside `output`: the output's name, a `.` and its suffix.
    #[must_use]
    pub fn path(self, output: &Path) -> PathBuf {
        let mut name = output.as_os_str().to_owned();
        name.push(".");
        name.push(self.suffix());
        PathBuf::from(name)
    }

    /// The flag that writes it.
    const fn flag(self) -> FteFlag {
        match self {
            Self::Fields => FteFlag::Dumpfields,
            Self::Symbols => FteFlag::Dumpsymbols,
            Self::AutoCvars => FteFlag::Dumpautocvars,
            Self::Localisation => FteFlag::Dumplocalisation,
            Self::Tags => FteFlag::Dumptags,
            Self::Opcodes => FteFlag::Dumpopcodes,
        }
    }

    /// Whether `flags`, those in force once every file is read, write it.
    pub(crate) fn written(self, flags: CompilerFlags) -> bool {
        flags.has(self.flag())
    }
}

impl Dump {
    /// `QCC_DumpFields`: `"%5i : (%s) %s\n"` of each field record's offset, basic type name and
    /// name, in the progs's order.
    pub(crate) fn fields(progs: &ProgsFile) -> Self {
        let mut text = String::new();
        for def in &progs.field_defs {
            // A type past the table reads past `basictypenames[]` in FTEQCC; here it is empty.
            let ty = usize::try_from(def.type_bits)
                .ok()
                .and_then(|number| BASIC_TYPE_NAMES.get(number))
                .copied()
                .unwrap_or_default();
            let name = c_string(&progs.strings, def.s_name);
            let _infallible = writeln!(text, "{:5} : ({ty}) {name}", def.ofs);
        }
        Self {
            file: DumpFile::Fields,
            bytes: text.into_bytes(),
        }
    }

    /// `QCC_DumpSymbolNames`: `"%s  %10i %s\n"` of each global definition in the order made,
    /// `data` for one initialised and `bss ` for any other, its bytes and its name; a local
    /// that is not static, an immediate and a vector's component are passed over.
    pub(crate) fn symbols(defs: &[Def], index: &ModuleIndex) -> Self {
        let mut text = String::new();
        let mut vector: Option<&str> = None;
        for def in defs {
            if def.scope.is_some() || def.name == "IMMEDIATE" {
                continue;
            }
            let component = vector.is_some_and(|head| {
                COMPONENTS
                    .iter()
                    .any(|suffix| def.name.strip_suffix(suffix) == Some(head))
            });
            if component {
                continue;
            }
            let held = def.ty.field_inner().unwrap_or_else(|| def.ty.clone());
            vector = (held.words() == VECTOR_WORDS).then_some(def.name.as_str());
            let words = held
                .type_words(index)
                .saturating_mul(def.count.unwrap_or(1));
            // `def->initialized`: given a value, a field its offset and a function its body or
            // builtin among them.
            let initialized = def.initialized
                || def.ty.field_inner().is_some()
                || def
                    .id
                    .and_then(|id| index.def(id))
                    .is_some_and(|definition| definition.initialized);
            let kind = if initialized { "data" } else { "bss " };
            let bytes = words.saturating_mul(WORD_BYTES);
            let _infallible = writeln!(text, "{kind}  {bytes:10} {}", def.name);
        }
        Self {
            file: DumpFile::Symbols,
            bytes: text.into_bytes(),
        }
    }

    /// `QCC_DumpOpcodes`: an `enum qcop_e` of every opcode below `OP_NUMREALOPS` by its
    /// `opname`, one `target` does not allow commented out, then `OP_NUMREALOPS`.
    pub(crate) fn opcodes(target: &OpcodeTarget) -> Self {
        let mut text = String::from("enum qcop_e {\n");
        for op in Op::ALL.into_iter().filter(|op| !op.is_internal()) {
            let comment = if target.valid(op) { "" } else { "// " };
            let _infallible = writeln!(text, "\t{comment}OP_{} = {},", op.name(), op.number());
        }
        let _infallible = write!(text, "\tOP_NUMREALOPS = {}\n}};\n", Op::Numrealops.number());
        Self {
            file: DumpFile::Opcodes,
            bytes: text.into_bytes(),
        }
    }

    /// `QCC_DumpAutoCvars`: for each global record named `autocvar_NAME` of a global the
    /// program defines, a `set NAME VALUE` of its value by its type, `"%g"` for a float or
    /// double, a vector's three in quotes, a string's in quotes, `//set NAME ?` for any other,
    /// with `\t//` and its comment after when it has one.
    pub(crate) fn auto_cvars(progs: &ProgsFile, places: &Places<'_>) -> Self {
        let mut text: Vec<u8> = Vec::new();
        for def in &progs.global_defs {
            let full = c_string(&progs.strings, def.s_name);
            let Some(name) = full.strip_prefix("autocvar_") else {
                continue;
            };
            let Some(id) = places.global(&full) else {
                continue;
            };
            let desc = places.comment(id).map_or_else(String::new, |desc| {
                format!("\t//{}", String::from_utf8_lossy(&desc))
            });
            let word = |n: u32| {
                usize::try_from(def.ofs.saturating_add(n))
                    .ok()
                    .and_then(|at| progs.globals.get(at))
                    .map_or(0, |slot| slot.bits())
            };
            let wide = || {
                let words: [u32; WIDE_WORDS] = [word(0), word(1)];
                u64::from(words[0]) | (u64::from(words[1]) << WORD_BITS)
            };
            let float = |n: u32| c_g(f64::from(f32::from_bits(word(n))));
            let value = match def.type_bits & !DEF_FLAGS {
                EV_FLOAT => format!("set {name}\t{}", float(0)),
                EV_DOUBLE => format!("set {name}\t{}", c_g(f64::from_bits(wide()))),
                EV_VECTOR => {
                    format!("set {name}\t\"{} {} {}\"", float(0), float(1), float(2))
                }
                EV_INTEGER => format!("set {name}\t{}", i32::from_ne_bytes(word(0).to_ne_bytes())),
                EV_UINT => format!("set {name}\t{}", word(0)),
                EV_INT64 => format!("set {name}\t{}", i64::from_ne_bytes(wide().to_ne_bytes())),
                EV_UINT64 => format!("set {name}\t{}", wide()),
                EV_STRING => {
                    let at = i32::from_ne_bytes(word(0).to_ne_bytes());
                    format!("set {name}\t\"{}\"", c_string(&progs.strings, at))
                }
                _ => format!("//set {name}\t ?"),
            };
            let mut line = format!("{value}{desc}\n").into_bytes();
            line.truncate(CFG_LINE.saturating_sub(1));
            text.extend_from_slice(&line);
        }
        Self {
            file: DumpFile::AutoCvars,
            bytes: text,
        }
    }

    /// `QCC_DumpLocalisation`: for each string definition of the chain named `dotranslate_`, a
    /// gettext entry: its comment as `#.` lines, `#: FILE:LINE` of where it was made, its
    /// string as `msgid` with C's escapes, a line feed with more after it splitting the string
    /// over lines, and an empty `msgstr`.
    pub(crate) fn localisation(
        chain: &[ChainDef],
        progs: &ProgsFile,
        places: &mut Places<'_>,
    ) -> Self {
        let mut text: Vec<u8> = Vec::new();
        for def in chain {
            if !def.name.starts_with("dotranslate_") || !def.string {
                continue;
            }
            if let Some(comment) = places.global(&def.name).and_then(|id| places.comment(id)) {
                text.extend_from_slice(POT_COMMENT);
                let mut line = POT_COMMENT.len();
                let mut bytes = comment.iter().peekable();
                while let Some(&byte) = bytes.next() {
                    if line >= POT_LINE.saturating_sub(POT_COMMENT_ROOM) {
                        break;
                    }
                    let escaped = match byte {
                        b'\n' if bytes.peek().is_some() => {
                            text.extend_from_slice(POT_COMMENT_BREAK);
                            line = line.saturating_add(POT_COMMENT_BREAK.len());
                            continue;
                        }
                        b'\n' => b'n',
                        b'\\' => b'\\',
                        b'"' => b'"',
                        b'\r' => b'r',
                        b'\t' => b't',
                        other => {
                            text.push(other);
                            line = line.saturating_add(1);
                            continue;
                        }
                    };
                    text.extend_from_slice(&[b'\\', escaped]);
                    line = line.saturating_add(2);
                }
                text.push(b'\n');
            }
            if let Some(location) = places.made_at(def) {
                let (file, line) = places.place(location);
                // "strip any extra macro info there...", past a drive letter's `:`.
                let mut colon = file.find(':');
                if let Some(at) = colon
                    && !file
                        .as_bytes()
                        .get(at.saturating_add(1))
                        .is_some_and(u8::is_ascii_digit)
                {
                    colon = file
                        .get(at.saturating_add(1)..)
                        .and_then(|rest| rest.find(':'))
                        .map(|next| next.saturating_add(at).saturating_add(1));
                }
                let file = colon.and_then(|at| file.get(..at)).unwrap_or(&file);
                text.extend_from_slice(format!("#: {file}:{line}\n").as_bytes());
            }
            let word = usize::try_from(def.ofs)
                .ok()
                .and_then(|at| progs.globals.get(at))
                .map_or(0, |slot| slot.bits());
            let string = c_string(&progs.strings, i32::from_ne_bytes(word.to_ne_bytes()));
            text.extend_from_slice(POT_MSGID);
            let mut line = POT_MSGID.len();
            let mut bytes = string.as_bytes().iter().peekable();
            while let Some(&byte) = bytes.next() {
                if line >= POT_LINE.saturating_sub(POT_STRING_ROOM) {
                    break;
                }
                let escaped = match byte {
                    b'\n'
                        if bytes.peek().is_some()
                            && line < POT_LINE.saturating_sub(POT_COMMENT_ROOM) =>
                    {
                        text.extend_from_slice(POT_MSGID_BREAK);
                        line = line.saturating_add(POT_MSGID_BREAK.len());
                        continue;
                    }
                    b'\\' => b'\\',
                    b'"' => b'"',
                    b'\n' => b'n',
                    b'\r' => b'r',
                    b'\t' => b't',
                    other => {
                        text.push(other);
                        line = line.saturating_add(1);
                        continue;
                    }
                };
                text.extend_from_slice(&[b'\\', escaped]);
                line = line.saturating_add(2);
            }
            text.extend_from_slice(b"\"\nmsgstr \"\"\n\n");
        }
        Self {
            file: DumpFile::Localisation,
            bytes: text,
        }
    }

    /// `QCC_DumpTags`: vi's tags, unsorted: each macro a file defined, as `Hash_Enumerate`
    /// walks `compconstantstable` of `buckets` buckets, then each type the program names, then
    /// each definition of the chain but an immediate and one whose name holds `.`, `[` or `*`:
    /// a function with a body at its body, and a function at its declaration, any other at its
    /// declaration, each with the function it belongs to, or for a static one `\file:`.
    pub(crate) fn tags(
        chain: &[ChainDef],
        macros: &[ModuleMacro],
        table: MacroTableShape,
        places: &mut Places<'_>,
    ) -> Self {
        let mut text = String::new();
        let mut ordered: Vec<(u32, u64, &ModuleMacro)> = macros
            .iter()
            .map(|mac| (table.bucket(&mac.name), mac.order, mac))
            .collect();
        // Each bucket's list holds the last added first.
        ordered.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        for (_, _, mac) in ordered {
            let (file, line) = places.place(mac.location);
            let _infallible = writeln!(text, "{}\t{file}\t{line};\"\td", mac.name);
        }
        let index = places.index;
        for &id in index.type_names() {
            let Some(definition) = index.def(id) else {
                continue;
            };
            if definition.name.is_empty() || definition.name.contains('<') {
                continue;
            }
            let (file, line) = places.place(definition.location);
            let _infallible = writeln!(text, "{}\t{file}\t{line};\"\tt", definition.name);
        }
        for def in chain {
            if def.name == "IMMEDIATE" || def.name.contains(['.', '[', '*']) {
                continue;
            }
            let scope_name = def
                .scope
                .and_then(|scope| index.def(scope))
                .map(|scope| scope.name.as_str());
            let scope = match scope_name {
                Some(function) if !function.contains(':') => format!("\tfunction:{function}\n"),
                Some(_) | None if def.id.is_some_and(|id| index.is_static(id)) => {
                    "\x0cile:\n".to_owned()
                }
                Some(_) | None => String::new(),
            };
            let made = places.made_at(def);
            if def.function {
                let body = def.id.and_then(|id| index.body_start(id));
                if let Some(body) = body {
                    let (file, line) = places.place(body);
                    let _infallible = writeln!(text, "{}\t{file}\t{line};\"\tf{scope}", def.name);
                }
                if let Some(made) = made {
                    let (file, line) = places.place(made);
                    let _infallible = writeln!(text, "{}\t{file}\t{line};\"\tp{scope}", def.name);
                }
            } else if let Some(made) = made {
                let (file, line) = places.place(made);
                let _infallible = writeln!(text, "{}\t{file}\t{line};\"\tv{scope}", def.name);
            }
        }
        Self {
            file: DumpFile::Tags,
            bytes: text.into_bytes(),
        }
    }
}

/// The NUL-terminated string at byte `at` of the string table `strings`, empty when `at` lies
/// outside it.
fn c_string(strings: &[u8], at: i32) -> String {
    let from = usize::try_from(at).ok().and_then(|at| strings.get(at..));
    let bytes = from.unwrap_or_default();
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(bytes.get(..end).unwrap_or_default()).into_owned()
}

/// `65536`, the bytes of `QCC_DumpLocalisation`'s line buffer, which bound what it writes.
const POT_LINE: usize = 65_536;

/// `DEF_SAVEGLOBAL | DEF_SHARED`, the flags `QCC_DumpAutoCvars` takes off a record's type.
const DEF_FLAGS: u32 = (1 << 15) | (1 << 14);

/// The words of a 64-bit value.
const WIDE_WORDS: usize = 2;

/// `sizeof(line)` of `QCC_DumpAutoCvars`, which `snprintf` cuts each line to, its NUL included.
const CFG_LINE: usize = 1024;

/// `etype_t`'s numbers `QCC_DumpAutoCvars` writes a value of.
const EV_STRING: u32 = 1;
const EV_FLOAT: u32 = 2;
const EV_VECTOR: u32 = 3;
const EV_INTEGER: u32 = 8;
const EV_UINT: u32 = 9;
const EV_INT64: u32 = 10;
const EV_UINT64: u32 = 11;
const EV_DOUBLE: u32 = 12;

/// A definition of FTEQCC's chain, `pr.def_head`, in the order made, as `QCC_DumpTags` and
/// `QCC_DumpLocalisation` read it (FTEF-21.41).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChainDef {
    /// Its name.
    name: String,
    /// The semantic model's definition it is.
    id: Option<DefId>,
    /// The function it belongs to, `def->scope`.
    scope: Option<DefId>,
    /// Its global offset.
    ofs: u32,
    /// For a `dotranslate_N` the compiler made, where it was made.
    made_at: Option<(FileId, usize)>,
    /// `def->type->type == ev_function && def->constant && !def->arraysize`.
    function: bool,
    /// `def->type->type == ev_string`.
    string: bool,
}

impl ChainDef {
    /// The chain of `program`'s definitions.
    pub(crate) fn of(program: &Program) -> Vec<Self> {
        program
            .defs()
            .iter()
            .enumerate()
            .map(|(place, def)| Self {
                name: def.name.clone(),
                id: def.id,
                scope: def.scope,
                ofs: def.ofs,
                made_at: program.translations.places.get(&place).copied(),
                function: def.ty.function().is_some() && def.constant && def.count.is_none(),
                string: def.ty.etype() == Etype::String,
            })
            .collect()
    }
}

/// What the dumps that name the source read of it: each definition's file and line, and the
/// comments after declarations (FTEF-21.41).
pub(crate) struct Places<'a> {
    db: &'a Db,
    input: &'a ModuleInput,
    index: &'a ModuleIndex,
    lines: HashMap<FileId, LineIndex>,
}

impl<'a> Places<'a> {
    /// The places of `db`'s module `input`, read as `index`, the analysis's.
    pub(crate) fn new(db: &'a Db, input: &'a ModuleInput, index: &'a ModuleIndex) -> Self {
        Self {
            db,
            input,
            index,
            lines: HashMap::new(),
        }
    }

    /// `s_filen` of `file`: the name the compiler is given it by, else its path in the module's
    /// directory.
    fn name(&self, file: FileId) -> String {
        if let Some(name) = self.input.names.get(&file) {
            return name.clone();
        }
        let path = self.db.file_path(file).unwrap_or_else(|| Path::new(""));
        let path = path.strip_prefix(&self.input.dir).unwrap_or(path);
        path.to_string_lossy().into_owned()
    }

    /// `s_filen` and `pr_source_line` at `location`.
    fn place(&mut self, location: Location) -> (String, i64) {
        let db = self.db;
        let index = self
            .lines
            .entry(location.file)
            .or_insert_with(|| LineIndex::new(db.file_text(location.file)));
        let line = i64::from(index.line(location.span.start));
        (self.name(location.file), line)
    }

    /// Where the definition `def` of the chain was made: its declaration's, or for a
    /// `dotranslate_N` the compiler made, its string's.
    fn made_at(&self, def: &ChainDef) -> Option<Location> {
        if let Some((unit, at)) = def.made_at {
            let file = *self.input.compiled.get(unit.index())?;
            return self.db.expanded_origins(file)?.locate(Span::new(at, at));
        }
        let id = def.id?;
        let definition = self.index.def(id)?;
        if definition.name != def.name {
            return None;
        }
        // A parameter is made where `QCC_PR_ParseImmediateStatements` reads its function's body.
        if definition.kind == DefKind::Param
            && let Some(body) = definition.owner.and_then(|f| self.index.body_start(f))
        {
            return Some(body);
        }
        Some(self.index.made_place(id).unwrap_or(definition.location))
    }

    /// The global named `name`.
    fn global(&self, name: &str) -> Option<DefId> {
        self.index
            .definitions()
            .find(|(_, def)| def.owner.is_none() && def.member_of.is_none() && def.name == name)
            .map(|(id, _)| id)
    }

    /// `def->comment` of the global `id`: the comment after the last `;` of a declaration of it
    /// that has one, else the description an `autocvar` call gave it.
    fn comment(&self, id: DefId) -> Option<Vec<u8>> {
        let after = self
            .index
            .comment_marks()
            .iter()
            .filter(|(def, _)| *def == id)
            .filter_map(|(_, at)| qcc_lex_comment(self.db.file_text(at.file), at.span.end))
            .last();
        after.or_else(|| self.index.description(id).map(<[u8]>::to_vec))
    }
}

/// How FTEQCC's macro table, `compconstantstable`, files a name: its buckets, `MAX_CONSTANTS`,
/// and whether names are hashed in any case, `Hash_AddInsensitive` under `-Fcaseinsens`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MacroTableShape {
    /// The buckets.
    pub(crate) buckets: u32,
    /// Whether a name is hashed in lower case.
    pub(crate) any_case: bool,
}

impl MacroTableShape {
    /// `Hash_Key(name, numbuckets)`, or `Hash_KeyInsensitive`: `key += ((key<<3) + (key>>28) +
    /// *name)` over the name's bytes, each a signed `char`, modulo the buckets.
    fn bucket(self, name: &str) -> u32 {
        let mut key: u32 = 0;
        for &byte in name.as_bytes() {
            let byte = if self.any_case {
                byte.to_ascii_lowercase()
            } else {
                byte
            };
            let signed = u32::from_ne_bytes(i32::from(i8::from_ne_bytes([byte])).to_ne_bytes());
            key = key.wrapping_add(
                (key << HASH_SHIFT_LEFT)
                    .wrapping_add(key >> HASH_SHIFT_RIGHT)
                    .wrapping_add(signed),
            );
        }
        key.checked_rem(self.buckets).unwrap_or(0)
    }
}
