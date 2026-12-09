// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler, Wolfgang Bumiller
// Copyright (C) 2026 QuakeC Studio contributors

//! What GMQCC's preprocessor reads from its command line (GMQ-30): the standard `-std=` selects
//! and its `-f` flags, for the macros `ftepp_create` defines before the first file.

use crate::fte_options::CommandLine;

/// The math constants `ftepp_math_constants` holds, each name and its body, which
/// `-fftepp-mathdefs` defines (GMQ-30.3).
const MATH_CONSTANTS: [(&str, &str); 14] = [
    ("M_E", "2.7182818284590452354"),
    ("M_LOG2E", "1.4426950408889634074"),
    ("M_LOG10E", "0.43429448190325182765"),
    ("M_LN2", "0.69314718055994530942"),
    ("M_LN10", "2.30258509299404568402"),
    ("M_PI", "3.14159265358979323846"),
    ("M_PI_2", "1.57079632679489661923"),
    ("M_PI_4", "0.78539816339744830962"),
    ("M_1_PI", "0.31830988618379067154"),
    ("M_2_PI", "0.63661977236758134308"),
    ("M_2_SQRTPI", "1.12837916709551257390"),
    ("M_SQRT2", "1.41421356237309504880"),
    ("M_SQRT1_2", "0.70710678118654752440"),
    ("M_TAU", "6.28318530717958647692"),
];

/// The flag that defines [`MATH_CONSTANTS`], `FTEPP_MATHDEFS` as `util_strtocmd` writes it.
const MATHDEFS: &str = "FTEPP_MATHDEFS";

/// `GMQCC_VERSION_MAJOR` and `GMQCC_VERSION_MINOR` (`gmqcc.h`), as `"%d"` writes them in quotes.
const GMQCC_VERSION: (&str, &str) = ("\"0\"", "\"3\"");

/// The version `ftepp_create` gives the `qcc` and `fteqcc` standards, "1.0".
const OLD_VERSION: (&str, &str) = ("\"1\"", "\"0\"");

/// The standard `-std=` selects, `OPTION_STANDARD`: `qcc` before any, as `main` starts with
/// `opts_init("progs.dat", COMPILER_QCC, (1024 << 3))`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Standard {
    /// `COMPILER_QCC`, `-std=qcc`.
    #[default]
    Qcc,
    /// `COMPILER_GMQCC`, `-std=gmqcc` or `-std=default`.
    Gmqcc,
    /// `COMPILER_FTEQCC`, `-std=fteqcc` or `-std=fte`.
    Fteqcc,
    /// `COMPILER_QCCX`, `-std=qccx`.
    Qccx,
}

impl Standard {
    /// The standard a `-std=` value names; `None` for one GMQCC refuses, "Unknown standard".
    fn named(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"gmqcc" | b"default" => Self::Gmqcc,
            b"qcc" => Self::Qcc,
            b"fte" | b"fteqcc" => Self::Fteqcc,
            b"qccx" => Self::Qccx,
            _ => return None,
        })
    }

    /// The macro `ftepp_create` defines for this standard, with no body.
    const fn define(self) -> &'static str {
        match self {
            Self::Qcc => "__STD_QCC__",
            Self::Gmqcc => "__STD_GMQCC__",
            Self::Fteqcc => "__STD_FTEQCC__",
            Self::Qccx => "__STD_QCCX__",
        }
    }

    /// The bodies of `__STD_VERSION_MAJOR__` and `__STD_VERSION_MINOR__` for this standard.
    const fn version(self) -> (&'static str, &'static str) {
        match self {
            Self::Qcc | Self::Fteqcc => OLD_VERSION,
            Self::Gmqcc | Self::Qccx => GMQCC_VERSION,
        }
    }
}

/// GMQCC's command line, read as its `main` reads it.
pub(crate) struct GmqccOptions<'a> {
    args: &'a [Vec<u8>],
}

impl<'a> GmqccOptions<'a> {
    pub(crate) fn new(line: &'a CommandLine) -> Self {
        Self { args: &line.args }
    }

    /// The standard the last `-std=` that names one selects.
    pub(crate) fn standard(&self) -> Standard {
        self.args
            .iter()
            .rev()
            .find_map(|arg| arg.strip_prefix(b"-std=").and_then(Standard::named))
            .unwrap_or_default()
    }

    /// Whether the `-f` flag `flag`, written as `util_strtocmd` makes it (upper case, `_` for
    /// `-`), is on: the last `-fNAME` sets it and `-fno-NAME` clears it; off before any.
    pub(crate) fn flag(&self, flag: &str) -> bool {
        let mut on = false;
        for arg in self.args {
            let Some(name) = arg.strip_prefix(b"-f") else {
                continue;
            };
            let command = command(name);
            if let Some(cleared) = command.strip_prefix(b"NO_") {
                if cleared == flag.as_bytes() {
                    on = false;
                }
            } else if command == flag.as_bytes() {
                on = true;
            }
        }
        on
    }

    /// The macros `ftepp_create` defines before the first file, each name and its body
    /// (GMQ-30.1 to GMQ-30.3): `GMQCC` and the standard's own with no body, the standard's
    /// version, `__NULL__` as `nil`, and under `-fftepp-mathdefs` the math constants.
    pub(crate) fn predefined(&self) -> Vec<(String, String)> {
        let standard = self.standard();
        let (major, minor) = standard.version();
        let mut defines = vec![
            ("GMQCC".to_owned(), String::new()),
            (standard.define().to_owned(), String::new()),
            ("__STD_VERSION_MINOR__".to_owned(), minor.to_owned()),
            ("__STD_VERSION_MAJOR__".to_owned(), major.to_owned()),
            ("__NULL__".to_owned(), "nil".to_owned()),
        ];
        if self.flag(MATHDEFS) {
            defines.extend(
                MATH_CONSTANTS
                    .iter()
                    .map(|&(name, value)| (name.to_owned(), value.to_owned())),
            );
        }
        defines
    }
}

/// What GMQCC's `compile_warning` does with a warning it finds (GMQ-34.1): from `opts.warn`, the
/// warning's `opts.werror` bit and `-fbail-on-werror`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GmqccReport {
    /// The warning is off: nothing is reported.
    Off,
    /// "warning".
    #[default]
    Warning,
    /// "Werror": an error, and the compiler goes on (`-fno-bail-on-werror`).
    Werror,
    /// "error": an error, and what found it stops (`BAIL_ON_WERROR`).
    Error,
}

/// Whether `-Oconst-fold-dce` is on: a constant float condition of an `if` or a `?:` takes one
/// branch and makes no code of the other (`fold::cond`, GMQ-34.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeadCodeFolding {
    /// Both branches are made, as at `-O0` and `-O1`.
    #[default]
    Off,
    /// The branch the condition never takes is made of nothing.
    On,
}

/// Whether `&&` and `||` jump past their right operand (`-fshort-logic` or `-fperl-logic`),
/// which makes blocks of their own (`ast_binary::codegen`, GMQ-34.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogicJumps {
    /// Both operands are read and combined, with no jump.
    #[default]
    Off,
    /// The right operand is read only when the left does not decide.
    On,
}

/// What GMQCC's command line sets for the checks its code generation makes (GMQ-34): the two
/// warnings it reports, and the options that decide which blocks a function's code is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GmqccCodegen {
    /// `WARN_MISSING_RETURN_VALUES`.
    pub missing_return_values: GmqccReport,
    /// `WARN_UNREACHABLE_CODE`.
    pub unreachable_code: GmqccReport,
    /// `OPTIM_CONST_FOLD_DCE`.
    pub dead_code_folding: DeadCodeFolding,
    /// `SHORT_LOGIC` or `PERL_LOGIC`.
    pub logic_jumps: LogicJumps,
}

/// The warning `WARN_MISSING_RETURN_VALUES` as `util_strtocmd` writes its option's name.
const MISSING_RETURN_VALUES: &[u8] = b"MISSING_RETURN_VALUES";
/// `WARN_UNREACHABLE_CODE`, likewise.
const UNREACHABLE_CODE: &[u8] = b"UNREACHABLE_CODE";
/// `opts_opt_oflag[OPTIM_CONST_FOLD_DCE]`: the `-O` level from which it is on.
const DEAD_CODE_FOLDING_LEVEL: u32 = 2;
/// The base `strtol` reads a level in.
const DECIMAL: i64 = 10;

/// One warning's `opts.warn` and `opts.werror` bits.
#[derive(Clone, Copy)]
struct WarningBits {
    on: Switch,
    werror: Switch,
}

/// A bit of GMQCC's options.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Switch {
    Clear,
    Set,
}

impl GmqccCodegen {
    /// GMQ-34.1: reads `line` as GMQCC's `options_parse` does, argument by argument: `-std=gmqcc`
    /// (or `default`) makes missing return values an error and turns short logic on; `-W`
    /// options turn a warning on or off (`-WNAME`, `-Wno-NAME`, `-Wall`, `-Wnone`) and make it an
    /// error or not (`-Werror-NAME`, `-Wno-error-NAME`, `-Werror`, `-Wno-error`); `-f` flags set
    /// `bail-on-werror`, `short-logic` and `perl-logic`; and `-O` a level or one
    /// optimization. Both warnings are on before any, neither an error, and bailing on.
    #[must_use]
    pub fn of(line: &CommandLine) -> Self {
        let mut missing = WarningBits {
            on: Switch::Set,
            werror: Switch::Clear,
        };
        let mut unreachable = missing;
        let mut bail = Switch::Set;
        let mut short = Switch::Clear;
        let mut perl = Switch::Clear;
        let mut folding = DeadCodeFolding::Off;
        let mut args = line.args.iter();
        while let Some(arg) = args.next() {
            if let Some(std) = arg.strip_prefix(b"-std=") {
                if Standard::named(std) == Some(Standard::Gmqcc) {
                    missing.werror = Switch::Set;
                    short = Switch::Set;
                }
            } else if let Some(name) = arg.strip_prefix(b"-f") {
                let name = command(name);
                let (set, name) = match name.strip_prefix(b"NO_") {
                    Some(cleared) => (Switch::Clear, cleared),
                    None => (Switch::Set, name.as_slice()),
                };
                match name {
                    b"BAIL_ON_WERROR" => bail = set,
                    b"SHORT_LOGIC" => short = set,
                    b"PERL_LOGIC" => perl = set,
                    _ => {}
                }
            } else if let Some(name) = arg.strip_prefix(b"-W") {
                let name = command(name);
                for (warning, bits) in [
                    (MISSING_RETURN_VALUES, &mut missing),
                    (UNREACHABLE_CODE, &mut unreachable),
                ] {
                    bits.read(&name, warning);
                }
            } else if let Some(value) = arg.strip_prefix(b"-O") {
                // `options_witharg`: the value is the rest of the argument, else the next one.
                let value = if value.is_empty() {
                    match args.next() {
                        Some(next) => next.as_slice(),
                        None => break,
                    }
                } else {
                    value
                };
                folding = folding.read(value);
            }
        }
        Self {
            missing_return_values: missing.report(bail),
            unreachable_code: unreachable.report(bail),
            dead_code_folding: folding,
            logic_jumps: if short == Switch::Set || perl == Switch::Set {
                LogicJumps::On
            } else {
                LogicJumps::Off
            },
        }
    }
}

impl WarningBits {
    /// One `-W` option, `name` as `util_strtocmd` wrote it, for the warning `warning`, which
    /// stands after `WARN_DEBUG`, so `-Wall` and `-Werror` take it.
    fn read(&mut self, name: &[u8], warning: &[u8]) {
        match name {
            b"NO_ERROR" | b"NO_ERROR_ALL" => self.werror = Switch::Clear,
            b"ERROR" | b"ERROR_ALL" => self.werror = Switch::Set,
            b"NONE" => self.on = Switch::Clear,
            b"ALL" => self.on = Switch::Set,
            _ => {
                if let Some(named) = name.strip_prefix(b"ERROR_") {
                    if named == warning {
                        self.werror = Switch::Set;
                    }
                } else if let Some(named) = name.strip_prefix(b"NO_ERROR_") {
                    if named == warning {
                        self.werror = Switch::Clear;
                    }
                } else if let Some(named) = name.strip_prefix(b"NO_") {
                    if named == warning {
                        self.on = Switch::Clear;
                    }
                } else if name == warning {
                    self.on = Switch::Set;
                }
            }
        }
    }

    /// What `compile_warning` does with the warning, bailing on an error or not.
    fn report(self, bail: Switch) -> GmqccReport {
        match (self.on, self.werror, bail) {
            (Switch::Clear, _, _) => GmqccReport::Off,
            (Switch::Set, Switch::Clear, _) => GmqccReport::Warning,
            (Switch::Set, Switch::Set, Switch::Clear) => GmqccReport::Werror,
            (Switch::Set, Switch::Set, Switch::Set) => GmqccReport::Error,
        }
    }
}

impl DeadCodeFolding {
    /// One `-O` value: a level (`strtol` of its leading digits, made 32 bits) turns folding on from
    /// [`DEAD_CODE_FOLDING_LEVEL`] and off below; `all` turns it on, `const-fold-dce` on and
    /// `no-const-fold-dce` off; any other optimization leaves it.
    fn read(self, value: &[u8]) -> Self {
        if value.first().is_some_and(u8::is_ascii_digit) {
            // `(uint32_t)strtol(argarg, nullptr, 10)`: the digits, `LONG_MAX` past it, the low
            // 32 bits kept.
            let long = value
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .try_fold(0_i64, |level, &digit| {
                    level
                        .checked_mul(DECIMAL)
                        .and_then(|l| l.checked_add(i64::from(digit.wrapping_sub(b'0'))))
                })
                .unwrap_or(i64::MAX);
            let level = u32::try_from(long & i64::from(u32::MAX)).unwrap_or(u32::MAX);
            return if level < DEAD_CODE_FOLDING_LEVEL {
                Self::Off
            } else {
                Self::On
            };
        }
        match command(value).as_slice() {
            b"ALL" | b"CONST_FOLD_DCE" => Self::On,
            b"NO_CONST_FOLD_DCE" => Self::Off,
            _ => self,
        }
    }
}

/// `util_strtocmd`: `name` upper-cased, each `-` a `_`.
fn command(name: &[u8]) -> Vec<u8> {
    name.iter()
        .map(|&b| {
            if b == b'-' {
                b'_'
            } else {
                b.to_ascii_uppercase()
            }
        })
        .collect()
}
