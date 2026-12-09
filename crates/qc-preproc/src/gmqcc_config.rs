// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler, Wolfgang Bumiller
// Copyright (C) 2026 QuakeC Studio contributors

//! GMQ-35: the file GMQCC reads its settings from after its command line, `gmqcc.ini` or
//! `gmqcc.cfg` in the directory it runs in, or the one `-config=FILE` names (`opts.cpp`,
//! `opts_ini_init`, `opts_ini_parse`, `opts_ini_load`). Each setting it makes is written as the
//! command-line option that makes it, so the command line's readers read both.

/// The files GMQCC looks for when no `-config=FILE` names one, in order.
pub const GMQCC_CONFIG_FILES: [&str; 2] = ["gmqcc.ini", "gmqcc.cfg"];

/// The option that names the file instead, `-config=FILE` (`options_long_gcc`).
const CONFIG_OPTION: &str = "-config=";

/// The flags a `[flags]` section sets (`opts.def`, `GMQCC_TYPE_FLAGS`).
const FLAGS: [&str; 34] = [
    "DARKPLACES_STRING_TABLE_BUG",
    "ADJUST_VECTOR_FIELDS",
    "FTEPP",
    "FTEPP_PREDEFS",
    "FTEPP_MATHDEFS",
    "FTEPP_INDIRECT_EXPANSION",
    "RELAXED_SWITCH",
    "SHORT_LOGIC",
    "PERL_LOGIC",
    "TRANSLATABLE_STRINGS",
    "INITIALIZED_NONCONSTANTS",
    "ASSIGN_FUNCTION_TYPES",
    "LNO",
    "CORRECT_TERNARY",
    "SINGLE_VECTOR_DEFS",
    "CORRECT_LOGIC",
    "TRUE_EMPTY_STRINGS",
    "FALSE_EMPTY_STRINGS",
    "UTF8",
    "BAIL_ON_WERROR",
    "LOOP_LABELS",
    "UNTYPED_NIL",
    "PERMISSIVE",
    "VARIADIC_ARGS",
    "LEGACY_VECTOR_MATHS",
    "EXPRESSIONS_FOR_BUILTINS",
    "RETURN_ASSIGNMENTS",
    "UNSAFE_VARARGS",
    "TYPELESS_STORES",
    "SORT_OPERANDS",
    "EMULATE_STATE",
    "ARITHMETIC_EXCEPTIONS",
    "SPLIT_VECTOR_PARAMETERS",
    "DEFAULT_ERASEABLE",
];

/// The warnings a `[warnings]` section turns on or off and an `[errors]` section makes errors
/// or not (`opts.def`, `GMQCC_TYPE_WARNS`).
const WARNINGS: [&str; 40] = [
    "UNINITIALIZED_GLOBAL",
    "DEBUG",
    "UNUSED_VARIABLE",
    "UNUSED_COMPONENT",
    "USED_UNINITIALIZED",
    "UNKNOWN_CONTROL_SEQUENCE",
    "EXTENSIONS",
    "FIELD_REDECLARED",
    "MISSING_RETURN_VALUES",
    "INVALID_PARAMETER_COUNT",
    "LOCAL_SHADOWS",
    "LOCAL_CONSTANTS",
    "VOID_VARIABLES",
    "IMPLICIT_FUNCTION_POINTER",
    "VARIADIC_FUNCTION",
    "FRAME_MACROS",
    "EFFECTLESS_STATEMENT",
    "END_SYS_FIELDS",
    "ASSIGN_FUNCTION_TYPES",
    "CPP",
    "MULTIFILE_IF",
    "DOUBLE_DECLARATION",
    "CONST_VAR",
    "MULTIBYTE_CHARACTER",
    "TERNARY_PRECEDENCE",
    "UNKNOWN_PRAGMAS",
    "UNREACHABLE_CODE",
    "UNKNOWN_ATTRIBUTE",
    "RESERVED_NAMES",
    "UNINITIALIZED_CONSTANT",
    "DIFFERENT_QUALIFIERS",
    "DIFFERENT_ATTRIBUTES",
    "DEPRECATED",
    "PARENTHESIS",
    "UNSAFE_TYPES",
    "BREAKDEF",
    "CONST_OVERWRITE",
    "DIRECTIVE_INMACRO",
    "BUILTINS",
    "INEXACT_COMPARES",
];

/// The optimizations an `[optimizations]` section sets (`opts.def`,
/// `GMQCC_TYPE_OPTIMIZATIONS`).
const OPTIMIZATIONS: [&str; 12] = [
    "PEEPHOLE",
    "TAIL_RECURSION",
    "OVERLAP_LOCALS",
    "LOCAL_TEMPS",
    "GLOBAL_TEMPS",
    "STRIP_CONSTANT_NAMES",
    "OVERLAP_STRINGS",
    "CALL_STORES",
    "VOID_RETURN",
    "VECTOR_COMPONENTS",
    "CONST_FOLD_DCE",
    "CONST_FOLD",
];

/// `util_isspace`.
const SPACES: [u8; 6] = *b" \t\n\x0b\x0c\r";

/// The byte-order mark `opts_ini_parse` skips at the start of the first line.
const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// The longest section name `section_data` holds, its terminator aside.
const SECTION_LENGTH: usize = 2047;

/// What a section sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Includes,
    Flags,
    Warnings,
    Errors,
    Optimizations,
}

impl Section {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "includes" => Self::Includes,
            "flags" => Self::Flags,
            "warnings" => Self::Warnings,
            "errors" => Self::Errors,
            "optimizations" => Self::Optimizations,
            _ => return None,
        })
    }

    /// The command-line option that sets `name` on or off, when the section has it.
    fn option(self, name: &str, on: Setting) -> Option<String> {
        let (names, set, clear): (&[&str], &str, &str) = match self {
            Self::Includes => return None,
            Self::Flags => (&FLAGS, "-f", "-fno-"),
            Self::Warnings => (&WARNINGS, "-W", "-Wno-"),
            Self::Errors => (&WARNINGS, "-Werror-", "-Wno-error-"),
            Self::Optimizations => (&OPTIMIZATIONS, "-O", "-Ono-"),
        };
        if !names.contains(&name) {
            return None;
        }
        let prefix = match on {
            Setting::On => set,
            Setting::Off => clear,
        };
        Some(format!(
            "{prefix}{}",
            name.to_ascii_lowercase().replace('_', "-")
        ))
    }
}

/// A setting's value, as `opts_ini_bool` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    On,
    Off,
}

impl Setting {
    /// `true`, `false`, or what `strtol` reads of a number, its sign and digits: off when it is
    /// 0 or no number.
    fn read(value: &str) -> Self {
        match value {
            "true" => return Self::On,
            "false" => return Self::Off,
            _ => {}
        }
        let number = value.strip_prefix(['+', '-']).unwrap_or(value);
        if number
            .bytes()
            .take_while(u8::is_ascii_digit)
            .any(|d| d != b'0')
        {
            Self::On
        } else {
            Self::Off
        }
    }
}

/// The message GMQCC prints of the file, an error that stops nothing: `FILE:LINE:0: error:
/// TEXT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmqccConfigMessage {
    /// The file it names: the one read, or the last that an `[includes]` section opened.
    pub file: String,
    /// The first line of the file read that has a problem, or a setting.
    pub line: usize,
    /// The text: the last setting's problem, empty when it had none.
    pub text: String,
}

/// The settings of GMQCC's file, and the message it prints of it (GMQ-35).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GmqccConfig {
    /// Each setting, as the command-line option that makes it, in order, read after the
    /// command line.
    pub options: Vec<String>,
    /// The message, when the file has a line with a problem or a setting.
    pub message: Option<GmqccConfigMessage>,
}

/// The state `opts_ini_parse` and `opts_ini_load` share.
struct Reading<'o> {
    open: &'o mut dyn FnMut(&str) -> Option<Vec<u8>>,
    config: GmqccConfig,
    /// `*errorhandle`: what the last setting's load said; `None` before any.
    said: Option<String>,
    /// `*parse_file`.
    file: String,
    /// The files being read, so one that includes itself is read once (GMQ-35.5).
    reading: Vec<String>,
}

impl GmqccConfig {
    /// The file GMQCC reads after `options`: the last `-config=FILE`, else
    /// [`GMQCC_CONFIG_FILES`] in turn.
    #[must_use]
    pub fn file_of(options: &[String]) -> Vec<String> {
        match options
            .iter()
            .rev()
            .find_map(|option| option.strip_prefix(CONFIG_OPTION))
        {
            Some(file) => vec![file.to_owned()],
            None => GMQCC_CONFIG_FILES.iter().map(|&f| f.to_owned()).collect(),
        }
    }

    /// GMQ-35.1 to GMQ-35.5: reads the file `name`, holding `text`, as `opts_ini_init` does,
    /// with `open` reading a file an `[includes]` section names.
    #[must_use]
    pub fn read(name: &str, text: &[u8], open: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Self {
        let mut reading = Reading {
            open,
            config: Self::default(),
            said: None,
            file: name.to_owned(),
            reading: vec![name.to_owned()],
        };
        let line = reading.parse(text);
        let mut config = reading.config;
        if line != 0 {
            config.message = Some(GmqccConfigMessage {
                file: reading.file,
                line,
                text: reading.said.unwrap_or_default(),
            });
        }
        config
    }
}

impl Reading<'_> {
    /// `opts_ini_parse`: each line in turn; the first line with a problem or a setting, or 0.
    fn parse(&mut self, text: &[u8]) -> usize {
        let mut error = 0;
        let mut section = String::new();
        for (index, line) in text.split_inclusive(|&b| b == b'\n').enumerate() {
            let number = index.saturating_add(1);
            let line = if index == 0 {
                line.strip_prefix(&BOM).unwrap_or(line)
            } else {
                line
            };
            let line = trim(line);
            match line.first() {
                None | Some(b';' | b'#') => {}
                Some(b'[') => {
                    let rest = line.get(1..).unwrap_or_default();
                    let end = next(rest, b']');
                    if rest.get(end) == Some(&b']') {
                        let name = rest.get(..end.min(SECTION_LENGTH)).unwrap_or_default();
                        section = String::from_utf8_lossy(name).into_owned();
                    } else if error == 0 {
                        error = number;
                    }
                }
                Some(_) => {
                    let mut end = next(line, b'=');
                    if line.get(end) != Some(&b'=') {
                        end = next(line, b':');
                    }
                    if matches!(line.get(end), Some(b'=' | b':')) {
                        let name = trim_end(line.get(..end).unwrap_or_default());
                        let value =
                            trim_start(line.get(end.saturating_add(1)..).unwrap_or_default());
                        let value = trim_end(value.get(..next(value, 0)).unwrap_or_default());
                        let name = String::from_utf8_lossy(name).into_owned();
                        let value = String::from_utf8_lossy(value).into_owned();
                        self.said = Some(self.load(&section, &name, &value));
                    } else if section == "includes" {
                        let name = String::from_utf8_lossy(line).into_owned();
                        self.said = Some(self.load(&section, &name, &name));
                    }
                    // A setting's load always says something, if only nothing, so its line is
                    // one too.
                    if error == 0 {
                        error = number;
                    }
                }
            }
        }
        error
    }

    /// `opts_ini_load`: one setting; what is wrong with it, or nothing.
    fn load(&mut self, section_name: &str, name: &str, value: &str) -> String {
        let section = Section::named(section_name);
        if section == Some(Section::Includes) {
            return self.include(value);
        }
        if let Some(option) = section.and_then(|s| s.option(name, Setting::read(value))) {
            self.config.options.push(option);
            return String::new();
        }
        match section {
            None | Some(Section::Errors) => format!("invalid_section `{section_name}`"),
            Some(_) => format!("invalid_variable `{name}` in section: `{section_name}`"),
        }
    }

    /// GMQ-35.4: the file `name` read in its place. The text is the included file's own: it is
    /// read with the include's text as its error handle, so its last setting's text is the
    /// include's, and "expected something", appended after that text's end, shows only when
    /// it had no setting.
    fn include(&mut self, name: &str) -> String {
        if self.reading.iter().any(|file| file == name) {
            return String::new();
        }
        let Some(text) = (self.open)(name) else {
            return format!("failed to open file `{name}' for inclusion");
        };
        let outer = self.said.take();
        self.reading.push(name.to_owned());
        let line = self.parse(&text);
        self.reading.pop();
        let nested = core::mem::replace(&mut self.said, outer);
        name.clone_into(&mut self.file);
        match (line, nested) {
            (0, _) => String::new(),
            (_, Some(said)) => said,
            (_, None) => "expected something".to_owned(),
        }
    }
}

/// `opts_ini_next`: where `c` is in `s`, or a `;` after a space, or the end.
fn next(s: &[u8], c: u8) -> usize {
    let mut last = false;
    for (at, &b) in s.iter().enumerate() {
        if b == 0 || b == c || (last && b == b';') {
            return at;
        }
        last = SPACES.contains(&b);
    }
    s.len()
}

/// `opts_ini_rstrip` and `opts_ini_lskip`.
fn trim(s: &[u8]) -> &[u8] {
    trim_start(trim_end(s))
}

/// `opts_ini_rstrip`: the spaces at the end gone.
fn trim_end(s: &[u8]) -> &[u8] {
    let end = s
        .iter()
        .rposition(|b| !SPACES.contains(b))
        .map_or(0, |at| at.saturating_add(1));
    s.get(..end).unwrap_or_default()
}

/// `opts_ini_lskip`: the spaces at the start gone.
fn trim_start(s: &[u8]) -> &[u8] {
    let start = s
        .iter()
        .position(|b| !SPACES.contains(b))
        .unwrap_or(s.len());
    s.get(start..).unwrap_or_default()
}
