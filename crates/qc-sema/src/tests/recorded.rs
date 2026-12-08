// SPDX-License-Identifier: GPL-3.0-or-later

//! The recorded cases: programs the pinned FTEQCC (fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e)
//! compiled, each with the diagnostics it printed, kept as JSON-lines files beside the tests that
//! read them. One row type per shape of case; each checks that the FTEQCC profile reports what
//! FTEQCC printed.

use qc_progs::Op;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};

use super::fteqcc_messages;

/// A JSON-lines file of recorded cases, one row a line, compiled into the test binary.
#[derive(Clone, Copy, Debug)]
pub(super) struct Table {
    name: &'static str,
    text: &'static str,
}

/// The [`Table`] of the JSON-lines file `$file`, a path relative to the module naming it.
macro_rules! table {
    ($file:literal) => {
        $crate::tests::recorded::Table::new($file, include_str!($file))
    };
}
pub(super) use table;

impl Table {
    /// The table of the file `name`, whose text is `text`.
    pub(super) const fn new(name: &'static str, text: &'static str) -> Self {
        Self { name, text }
    }

    /// Each row of the table, in order; a line that is no row fails the test with its number.
    pub(super) fn rows<T: DeserializeOwned>(self) -> Vec<T> {
        (1_usize..)
            .zip(self.text.lines())
            .map(|(number, line)| {
                serde_json::from_str(line).unwrap_or_else(|e| panic!("{}:{number}: {e}", self.name))
            })
            .collect()
    }
}

/// The definitions every [`PreludeCase`] is compiled after: the programs' lines before their
/// last, shared by the cases.
const PRELUDES: Table = table!("preludes.jsonl");

/// The definitions a [`PreludeCase`] is compiled after, by [`PreludeId`].
#[derive(Debug)]
struct Preludes(Vec<String>);

impl Preludes {
    /// The preludes of `table`, a row each.
    fn load(table: Table) -> Self {
        Self(table.rows())
    }

    /// The text of the prelude `id`.
    fn text(&self, id: PreludeId) -> &str {
        self.0
            .get(id.0)
            .unwrap_or_else(|| panic!("no prelude {}", id.0))
    }
}

/// A prelude's place in its [`Preludes`].
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(transparent)]
pub(super) struct PreludeId(usize);

impl PreludeId {
    /// The prelude at `index`.
    pub(super) const fn new(index: usize) -> Self {
        Self(index)
    }
}

/// A program of a prelude and a last line.
#[derive(Debug, Deserialize)]
pub(super) struct PreludeCase {
    prelude: PreludeId,
    source: String,
    expected: Vec<String>,
}

impl PreludeCase {
    /// Each of `cases` after its prelude, reported as FTEQCC reports it.
    pub(super) fn check_all(cases: &[Self]) {
        let preludes = Preludes::load(PRELUDES);
        for case in cases {
            case.check(&preludes);
        }
    }

    /// The case of the prelude `prelude` and the last line `source`, which FTEQCC reports as
    /// `expected`: a case written in a test.
    pub(super) fn new(prelude: PreludeId, source: &str, expected: &[&str]) -> Self {
        Self {
            prelude,
            source: source.to_owned(),
            expected: expected.iter().map(|&m| m.to_owned()).collect(),
        }
    }

    /// The prelude, a line break and the last line, reported as FTEQCC reports them.
    fn check(&self, preludes: &Preludes) {
        let program = format!("{}\n{}\n", preludes.text(self.prelude), self.source);
        assert_eq!(fteqcc_messages(&program), self.expected, "{program}");
    }
}

/// A target FTEQCC's `#pragma target` names.
#[derive(Clone, Copy, Debug, Deserialize)]
pub(super) enum Target {
    /// `standard`, id's opcodes.
    #[serde(rename = "standard")]
    Standard,
    /// `fte`.
    #[serde(rename = "fte")]
    Fte,
    /// `hexen2`.
    #[serde(rename = "hexen2")]
    Hexen2,
    /// `dp`, DarkPlaces.
    #[serde(rename = "dp")]
    Dp,
    /// `kk7`.
    #[serde(rename = "kk7")]
    Kk7,
}

impl Target {
    /// The `#pragma target` line that selects it.
    fn pragma(self) -> &'static str {
        match self {
            Self::Standard => "#pragma target standard\n",
            Self::Fte => "#pragma target fte\n",
            Self::Hexen2 => "#pragma target hexen2\n",
            Self::Dp => "#pragma target dp\n",
            Self::Kk7 => "#pragma target kk7\n",
        }
    }
}

/// A statement in a body after some definitions, on a target, or on the default one where the
/// case names none.
#[derive(Debug, Deserialize)]
pub(super) struct TargetCase {
    #[serde(default)]
    target: Option<Target>,
    statement: String,
    expected: Vec<String>,
}

impl TargetCase {
    /// The target's pragma, `defs` and a function whose body is the statement, reported as
    /// FTEQCC reports them.
    pub(super) fn check(&self, defs: &str) {
        let pragma = self.target.map_or("", Target::pragma);
        let program = format!("{pragma}{defs}\nvoid() g = {{ {} }};\n", self.statement);
        assert_eq!(fteqcc_messages(&program), self.expected, "{program}");
    }
}

/// A flag a case enables with `#pragma flag enable`.
#[derive(Clone, Copy, Debug, Deserialize)]
pub(super) enum Flag {
    /// `lax`.
    #[serde(rename = "lax")]
    Lax,
}

impl Flag {
    /// The `#pragma flag enable` line that enables it.
    fn pragma(self) -> &'static str {
        match self {
            Self::Lax => "#pragma flag enable lax\n",
        }
    }
}

/// A statement in a body after some definitions, on a target with some flags enabled.
#[derive(Debug, Deserialize)]
pub(super) struct FlaggedCase {
    target: Target,
    #[serde(default)]
    flags: Vec<Flag>,
    statement: String,
    expected: Vec<String>,
}

impl FlaggedCase {
    /// The target's and the flags' pragmas, `defs` and a function whose body is the statement,
    /// reported as FTEQCC reports them.
    pub(super) fn check(&self, defs: &str) {
        let pragmas: String = std::iter::once(self.target.pragma())
            .chain(self.flags.iter().map(|flag| flag.pragma()))
            .collect();
        let program = format!("{pragmas}{defs}\nvoid() g = {{ {} }};\n", self.statement);
        assert_eq!(fteqcc_messages(&program), self.expected, "{program}");
    }
}

/// A piece of source, a whole program or a part a test places in one.
#[derive(Debug, Deserialize)]
pub(super) struct SourceCase {
    source: String,
    expected: Vec<String>,
}

impl SourceCase {
    /// The program `program` makes of the source, reported as FTEQCC reports it.
    pub(super) fn check(&self, program: impl FnOnce(&str) -> String) {
        let program = program(&self.source);
        assert_eq!(fteqcc_messages(&program), self.expected, "{program}");
    }
}

/// An expression whose opcode folds.
#[derive(Debug, Deserialize)]
pub(super) struct Fold {
    #[serde(deserialize_with = "op_named")]
    op: Op,
    expr: String,
    expected: Vec<String>,
}

impl Fold {
    /// The program `program` makes of the expression, reported as FTEQCC reports it.
    pub(super) fn check(&self, program: impl FnOnce(&str) -> String) {
        let program = program(&self.expr);
        let op = self.op;
        assert_eq!(fteqcc_messages(&program), self.expected, "{op:?} {program}");
    }
}

/// A type a global a [`OneSidedFold`] initialises is declared.
#[derive(Clone, Copy, Debug, Deserialize)]
pub(super) enum ValueType {
    /// `float`.
    #[serde(rename = "float")]
    Float,
    /// `int`.
    #[serde(rename = "int")]
    Int,
    /// `__uint`.
    #[serde(rename = "__uint")]
    Uint,
    /// `vector`.
    #[serde(rename = "vector")]
    Vector,
}

impl ValueType {
    /// The keyword that declares it.
    pub(super) fn keyword(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Int => "int",
            Self::Uint => "__uint",
            Self::Vector => "vector",
        }
    }
}

/// An expression with one operand constant, a global's initialiser.
#[derive(Debug, Deserialize)]
pub(super) struct OneSidedFold {
    #[serde(deserialize_with = "op_named")]
    op: Op,
    ty: ValueType,
    expr: String,
    expected: Vec<String>,
}

impl OneSidedFold {
    /// The program `program` makes of the global's type and initialiser, reported as FTEQCC
    /// reports it.
    pub(super) fn check(&self, program: impl FnOnce(ValueType, &str) -> String) {
        let program = program(self.ty, &self.expr);
        let op = self.op;
        assert_eq!(fteqcc_messages(&program), self.expected, "{op:?} {program}");
    }
}

/// The opcode a case writes by its row's `opname`, as FTEQCC's messages name it.
fn op_named<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Op, D::Error> {
    let name = String::deserialize(deserializer)?;
    Op::named(&name).ok_or_else(|| D::Error::custom(format!("no opcode {name}")))
}
