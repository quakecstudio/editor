// SPDX-License-Identifier: GPL-3.0-or-later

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
            let command: Vec<u8> = name
                .iter()
                .map(|&b| {
                    if b == b'-' {
                        b'_'
                    } else {
                        b.to_ascii_uppercase()
                    }
                })
                .collect();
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
