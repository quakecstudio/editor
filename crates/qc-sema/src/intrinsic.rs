// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQCC's intrinsics (GMQ-33): the functions `intrin.cpp` builds as a program names them, each
//! `__builtin_NAME`, most also found by an alias, the bare `NAME`, when the program has no
//! definition of it. GMQCC builds each as an AST the first time it is named; here each is
//! written as the QuakeC its AST is, which the compiler reads as a file of its own
//! ([`crate::Db::analyze_module`]). A call of one with constant arguments is folded with C's
//! `<math.h>` (`fold::intrinsic`).

use std::collections::BTreeSet;

/// `__builtin_`, the prefix of every intrinsic's name (`kPrefixLength`).
const PREFIX: &str = "__builtin_";

/// The intrinsic a call of which is the string of its argument's type (GMQ-33.6).
pub const DEBUG_TYPESTRING: &str = "__builtin_debug_typestring";

/// `QC_POW_EPSILON`, how near `pow`'s search comes to its exponent.
const POW_EPSILON: &str = "0.00001";

/// The number of terms `exp` sums, `i < 200`.
const EXP_TERMS: &str = "200";

/// The bases of the `log` variants, as `intrin.cpp` writes them: `log_variant("log",
/// 2.7182818284590452354)`, `log10` and `log2`.
const E: &str = "2.7182818284590452354";
const TEN: &str = "10";
const TWO: &str = "2";

/// One of GMQCC's intrinsics, a row of `intrin.cpp`'s `intrinsics` table. `__builtin_logb` is
/// [`Intrinsic::Log2`]: `logb_` returns `log_variant("log2", 2)`, the same function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Intrinsic {
    Isfinite,
    Isinf,
    Isnan,
    Isnormal,
    Signbit,
    Acosh,
    Asinh,
    Atanh,
    Exp,
    Exp2,
    Expm1,
    Mod,
    Pow,
    Fabs,
    Log,
    Log10,
    Log2,
    Lshift,
    Rshift,
    Epsilon,
    Nan,
    Inf,
    Ln,
}

/// Every intrinsic, in the table's order.
const ALL: [Intrinsic; 23] = [
    Intrinsic::Isfinite,
    Intrinsic::Isinf,
    Intrinsic::Isnan,
    Intrinsic::Isnormal,
    Intrinsic::Signbit,
    Intrinsic::Acosh,
    Intrinsic::Asinh,
    Intrinsic::Atanh,
    Intrinsic::Exp,
    Intrinsic::Exp2,
    Intrinsic::Expm1,
    Intrinsic::Mod,
    Intrinsic::Pow,
    Intrinsic::Fabs,
    Intrinsic::Log,
    Intrinsic::Log10,
    Intrinsic::Log2,
    Intrinsic::Lshift,
    Intrinsic::Rshift,
    Intrinsic::Epsilon,
    Intrinsic::Nan,
    Intrinsic::Inf,
    Intrinsic::Ln,
];

/// Whether a module's first compiled file declares the GMQCC intrinsics it names (GMQ-33.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intrinsics {
    /// No file declares them: each the module names is wanted.
    #[default]
    Undeclared,
    /// The first file declares them, and its definitions are the intrinsics.
    DeclaredFirst,
}

/// How a program named an intrinsic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spelling {
    /// By its name, `__builtin_NAME`.
    Name,
    /// By its alias, which GMQCC warns of (GMQ-33.2).
    Alias,
}

/// What an intrinsic's body calls: a function the program defines with a builtin number, or
/// another intrinsic; `None` when it is neither, GMQCC's "need function" error (GMQ-33.4).
pub(crate) type Callee<'a> = &'a dyn Fn(&str) -> Option<String>;

impl Intrinsic {
    /// Its name less the prefix, as `intrin::value` is given it.
    const fn short(self) -> &'static str {
        match self {
            Self::Isfinite => "isfinite",
            Self::Isinf => "isinf",
            Self::Isnan => "isnan",
            Self::Isnormal => "isnormal",
            Self::Signbit => "signbit",
            Self::Acosh => "acosh",
            Self::Asinh => "asinh",
            Self::Atanh => "atanh",
            Self::Exp => "exp",
            Self::Exp2 => "exp2",
            Self::Expm1 => "expm1",
            Self::Mod => "mod",
            Self::Pow => "pow",
            Self::Fabs => "fabs",
            Self::Log => "log",
            Self::Log10 => "log10",
            Self::Log2 => "log2",
            Self::Lshift => "lshift",
            Self::Rshift => "rshift",
            Self::Epsilon => "epsilon",
            Self::Nan => "nan",
            Self::Inf => "inf",
            Self::Ln => "ln",
        }
    }

    /// Its function's name, `__builtin_NAME`.
    #[must_use]
    pub fn name(self) -> String {
        format!("{PREFIX}{}", self.short())
    }

    /// The bare name the table gives it as its alias; `lshift`, `rshift`, `epsilon`, `nan`,
    /// `inf` and `ln` have none.
    const fn alias(self) -> Option<&'static str> {
        match self {
            Self::Lshift | Self::Rshift | Self::Epsilon | Self::Nan | Self::Inf | Self::Ln => None,
            _ => Some(self.short()),
        }
    }

    /// The number of arguments the table gives it, which a folded call has (`do_fold`).
    const fn arity(self) -> usize {
        match self {
            Self::Epsilon | Self::Nan | Self::Inf => 0,
            Self::Mod | Self::Pow | Self::Lshift | Self::Rshift | Self::Ln => 2,
            _ => 1,
        }
    }

    /// The intrinsic a name the program does not define names, and how (`intrin::func`): by
    /// its name, `__builtin_logb` included, or by its alias, `logb` included.
    #[must_use]
    pub fn called(name: &str) -> Option<(Self, Spelling)> {
        let logb = |spelling| Some((Self::Log2, spelling));
        if let Some(short) = name.strip_prefix(PREFIX) {
            if short == "logb" {
                return logb(Spelling::Name);
            }
            return ALL
                .into_iter()
                .find(|i| i.short() == short)
                .map(|i| (i, Spelling::Name));
        }
        if name == "logb" {
            return logb(Spelling::Alias);
        }
        ALL.into_iter()
            .find(|i| i.alias() == Some(name))
            .map(|i| (i, Spelling::Alias))
    }

    /// The intrinsic whose function is named `name`, the program's own definition aside.
    pub(crate) fn of_function(name: &str) -> Option<Self> {
        let short = name.strip_prefix(PREFIX)?;
        ALL.into_iter().find(|i| i.short() == short)
    }

    /// The names its body calls through `func_self`, in the order it makes the calls.
    const fn dependencies(self) -> &'static [&'static str] {
        match self {
            Self::Isfinite => &["isnan", "isinf"],
            Self::Isnormal => &["isfinite"],
            Self::Acosh | Self::Asinh => &["log", "sqrt"],
            Self::Atanh => &["log"],
            Self::Exp2 => &["pow"],
            Self::Expm1 => &["exp"],
            Self::Pow => &["sqrt", "fabs"],
            Self::Mod => &["floor"],
            Self::Log | Self::Log10 | Self::Log2 => &["__builtin_ln"],
            Self::Lshift | Self::Rshift => &["pow", "floor"],
            Self::Ln => &["__builtin_epsilon", "__builtin_nan"],
            Self::Isinf
            | Self::Isnan
            | Self::Signbit
            | Self::Exp
            | Self::Fabs
            | Self::Epsilon
            | Self::Nan
            | Self::Inf => &[],
        }
    }

    /// The intrinsic `func_self` takes for a dependency named `name` when the program defines
    /// no builtin of it: by name, then by alias.
    pub(crate) fn dependency(name: &str) -> Option<Self> {
        ALL.into_iter()
            .find(|i| i.name() == name)
            .or_else(|| ALL.into_iter().find(|i| i.alias() == Some(name)))
    }

    /// C's `<math.h>` of constant arguments, `fold::intrinsic`, when the call has as many as
    /// the table says (GMQ-33.3); `None` for the intrinsics GMQCC does not fold: the `log`s,
    /// `ln` and the shifts.
    #[must_use]
    pub fn fold(self, args: &[f32]) -> Option<f32> {
        if args.len() != self.arity() {
            return None;
        }
        let truth = |b: bool| if b { 1.0 } else { 0.0 };
        let a = args.first().copied().unwrap_or_default();
        let b = args.get(1).copied().unwrap_or_default();
        Some(match self {
            Self::Isfinite => truth(a.is_finite()),
            Self::Isinf => truth(a.is_infinite()),
            Self::Isnan => truth(a.is_nan()),
            Self::Isnormal => truth(a.is_normal()),
            Self::Signbit => truth(a.is_sign_negative()),
            Self::Acosh => a.acosh(),
            Self::Asinh => a.asinh(),
            // `(float)atanh(immvalue_float(a))`: the double's, made a float.
            Self::Atanh => double_to_float(f64::from(a).atanh()),
            Self::Exp => a.exp(),
            Self::Exp2 => a.exp2(),
            Self::Expm1 => a.exp_m1(),
            // `fmodf`, whose remainder has the dividend's sign, as Rust's `%` of floats.
            #[expect(
                clippy::modulo_arithmetic,
                reason = "spec GMQ-33.3: `fmodf`, the remainder with the dividend's sign"
            )]
            Self::Mod => a % b,
            Self::Pow => a.powf(b),
            Self::Fabs => a.abs(),
            Self::Nan => f32::NAN,
            // `do { eps /= 2.0f; } while ((1.0f + (eps / 2.0f)) != 1.0f);` from 1.
            Self::Epsilon => f32::EPSILON,
            Self::Inf => f32::INFINITY,
            Self::Log | Self::Log10 | Self::Log2 | Self::Lshift | Self::Rshift | Self::Ln => {
                return None;
            }
        })
    }

    /// The QuakeC of its function, as `intrin.cpp` builds its AST (GMQ-33.1), each callee
    /// named by `callee`; `None` when one is missing.
    fn source(self, callee: Callee<'_>) -> Option<String> {
        let name = self.name();
        let call = |dependency: &str| callee(dependency);
        let body = match self {
            Self::Isnan => "float y;\n    y = x;\n    return x != y;".to_owned(),
            Self::Isinf => "return (x != 0) && (x + x == x);".to_owned(),
            Self::Isfinite => format!("return !({}(x) || {}(x));", call("isnan")?, call("isinf")?),
            Self::Isnormal => format!("return {}(x);", call("isfinite")?),
            Self::Signbit => "return (x < 0) ? 1 : 0;".to_owned(),
            Self::Acosh | Self::Asinh => {
                let sign = if self == Self::Acosh { '-' } else { '+' };
                let log = call("log")?;
                let sqrt = call("sqrt")?;
                format!("return {log}(x + {sqrt}((x * x) {sign} 1));")
            }
            Self::Atanh => {
                format!("0.5 * {}((1 + x) / (1 - x));", call("log")?)
            }
            Self::Exp => format!(
                "float sum, acc, i;\n    sum = 1;\n    acc = 1;\n    \
                 for (i = 1; i < {EXP_TERMS}; i += 1)\n        sum += (acc *= x / i);\n    \
                 return sum;"
            ),
            Self::Exp2 => format!("return {}(2, x);", call("pow")?),
            Self::Expm1 => format!("return {}(x) - 1;", call("exp")?),
            Self::Mod => format!(
                "float div, sign;\n    div = a / b;\n    sign = (div < 0) ? -1 : 1;\n    \
                 return a - b * (sign * {}(sign * div));",
                call("floor")?
            ),
            Self::Pow => {
                let sqrt = call("sqrt")?;
                let fabs = call("fabs")?;
                format!(
                    "float result, low, high, mid, square, accumulate;\n    \
                     if (e == 0)\n        return 1;\n    \
                     if (e == 1)\n        return b;\n    \
                     if (e < 0)\n        return 1 / {name}(b, -e);\n    \
                     if (e >= 1) {{\n        result = {name}(b, e / 2);\n        \
                     return result * result;\n    }}\n    \
                     low = 0;\n    high = 1;\n    square = {sqrt}(b);\n    \
                     accumulate = square;\n    mid = high / 2;\n    \
                     while ({fabs}(mid - e) > {POW_EPSILON}) {{\n        \
                     square = {sqrt}(square);\n        \
                     if (mid < e) {{\n            low = mid;\n            \
                     accumulate *= square;\n        }} else {{\n            high = mid;\n            \
                     accumulate *= (1 / square);\n        }}\n        \
                     mid = (low + high) / 2;\n    }}\n    \
                     return accumulate;"
                )
            }
            Self::Fabs => "return (x <= 0) ? -x : x;".to_owned(),
            Self::Log | Self::Log10 | Self::Log2 => {
                let base = match self {
                    Self::Log => E,
                    Self::Log10 => TEN,
                    _ => TWO,
                };
                format!("return {}(x, {base});", call("__builtin_ln")?)
            }
            Self::Lshift | Self::Rshift => {
                let op = if self == Self::Lshift { '*' } else { '/' };
                format!("return {}(a {op} {}(2, b));", call("floor")?, call("pow")?)
            }
            Self::Epsilon => "float eps;\n    eps = 0;\n    do {\n        eps /= 2;\n    } \
                              while ((1 + eps * 2) != 1);\n    return eps;"
                .to_owned(),
            Self::Nan => "float x;\n    x = 0;\n    return x / x;".to_owned(),
            Self::Inf => "float x, y;\n    x = 0;\n    y = 1;\n    return x / y;".to_owned(),
            Self::Ln => {
                let epsilon = call("__builtin_epsilon")?;
                let nan = call("__builtin_nan")?;
                format!(
                    "float whole, nth, sign, eps, A_i, B_i, A_iminus1, B_iminus1;\n    \
                     float b_iplus1, A_iplus1, B_iplus1, base2, n2, newbase2;\n    \
                     sign = 1;\n    eps = {epsilon}();\n    \
                     A_i = 1;\n    B_i = 0;\n    A_iminus1 = 0;\n    B_iminus1 = 1;\n    \
                     {{\n        if (power <= 0 || base <= 0)\n            return {nan}();\n        \
                     if (power < 1) {{\n            power = 1 / power;\n            \
                     sign *= -1;\n            sign *= -1;\n        }}\n        \
                     if (base < 1) {{\n            base = 1 / base;\n        }}\n    }}\n    \
                     for (; 1;) {{\n        whole = power;\n        nth = 0;\n        \
                     while (whole >= base) {{\n            base2 = base;\n            \
                     n2 = 1;\n            newbase2 = base2 * base2;\n            \
                     while (whole >= newbase2) {{\n                base2 = newbase2;\n                \
                     n2 *= 2;\n                newbase2 *= newbase2;\n            }}\n            \
                     whole /= base2;\n            nth += n2;\n        }}\n        \
                     b_iplus1 = nth;\n        A_iplus1 = b_iplus1 * A_i + A_iminus1;\n        \
                     B_iplus1 = b_iplus1 * B_i + B_iminus1;\n        A_iminus1 = A_i;\n        \
                     B_iminus1 = B_i;\n        A_i = A_iplus1;\n        B_i = B_iplus1;\n        \
                     if (whole <= 1 + eps)\n            break;\n        \
                     power = base;\n        base = whole;\n    }}\n    \
                     return sign * (A_i / B_i);"
                )
            }
        };
        Some(format!("{}{{\n    {body}\n}}\n", self.signature()))
    }

    /// The head of its definition: a float function of its parameters.
    fn signature(self) -> String {
        let params: Vec<String> = self
            .parameters()
            .iter()
            .map(|name| format!("float {name}"))
            .collect();
        format!("float {}({})", self.name(), params.join(", "))
    }

    /// Its declaration, with no body and no parameter names: a name the program's macros
    /// replace is not written before the program's first file (GMQ-33.7).
    fn declaration(self) -> String {
        let params = vec!["float"; self.parameters().len()];
        format!("float {}({});\n", self.name(), params.join(", "))
    }

    /// The names of its parameters.
    const fn parameters(self) -> &'static [&'static str] {
        match self {
            Self::Epsilon | Self::Nan | Self::Inf => &[],
            Self::Mod | Self::Lshift | Self::Rshift => &["a", "b"],
            Self::Pow => &["b", "e"],
            Self::Ln => &["power", "base"],
            _ => &["x"],
        }
    }
}

/// `(float)` of a double, C's conversion of a value too large for a float to infinity.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec GMQ-33.3: `(float)atanh(...)`, C's conversion of the double"
)]
const fn double_to_float(value: f64) -> f32 {
    value as f32
}

/// The intrinsics a module names, and the two files that make them (GMQ-33.1): their
/// declarations, compiled before the module's first file so every file can call them, and their
/// bodies, compiled after its last so each calls the program's builtins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntrinsicFiles {
    /// The declaration of each intrinsic made.
    pub declarations: String,
    /// The function of each intrinsic made.
    pub definitions: String,
}

/// Why an intrinsic a module names is not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unmade {
    /// "need function `NAME', compiler depends on it for `__builtin_X'" (GMQ-33.4).
    Missing { name: String, from: Intrinsic },
    /// `__builtin_atanh`, whose body returns nothing, which its generation reports: "failed to
    /// generate function __builtin_atanh" (GMQ-33.8).
    Failed(Intrinsic),
}

impl Unmade {
    /// GMQCC's message.
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Missing { name, from } => format!(
                "need function `{name}', compiler depends on it for `{PREFIX}{}'",
                from.short()
            ),
            Self::Failed(intrinsic) => {
                format!("failed to generate function {}", intrinsic.name())
            }
        }
    }
}

impl IntrinsicFiles {
    /// The intrinsics `wanted` and every one they call, made with `builtin` telling which
    /// names the program defines with a builtin number (`func_self`): the files, and each
    /// intrinsic named that is not made, with why.
    pub(crate) fn make(
        wanted: &[Intrinsic],
        builtin: &dyn Fn(&str) -> bool,
    ) -> (Self, Vec<(Intrinsic, Unmade)>) {
        let mut made: BTreeSet<Intrinsic> = BTreeSet::new();
        let mut order: Vec<Intrinsic> = Vec::new();
        let mut unmade = Vec::new();
        for &root in wanted {
            let mut stack = vec![root];
            while let Some(intrinsic) = stack.pop() {
                if made.contains(&intrinsic) {
                    continue;
                }
                made.insert(intrinsic);
                if intrinsic == Intrinsic::Atanh {
                    unmade.push((root, Unmade::Failed(intrinsic)));
                    continue;
                }
                for &name in intrinsic.dependencies() {
                    if builtin(name) {
                        continue;
                    }
                    match Intrinsic::dependency(name) {
                        Some(dependency) => stack.push(dependency),
                        None => unmade.push((
                            root,
                            Unmade::Missing {
                                name: name.to_owned(),
                                from: intrinsic,
                            },
                        )),
                    }
                }
                order.push(intrinsic);
            }
        }
        let callee = |name: &str| {
            if builtin(name) {
                return Some(name.to_owned());
            }
            Intrinsic::dependency(name).map(Intrinsic::name)
        };
        let mut files = Self::default();
        if !unmade.is_empty() {
            return (files, unmade);
        }
        for intrinsic in order {
            if let Some(source) = intrinsic.source(&callee) {
                files.declarations.push_str(&intrinsic.declaration());
                files.definitions.push_str(&source);
            }
        }
        files.definitions.insert_str(0, &files.undefines());
        (files, unmade)
    }

    /// GMQ-33.7: an `#undef` of every word the definitions name, so no macro of the program
    /// replaces one, as none reaches the AST GMQCC builds. The definitions are the last file,
    /// so nothing after them loses a macro.
    fn undefines(&self) -> String {
        let words: BTreeSet<&str> = self
            .definitions
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
            .collect();
        let mut undefines = String::new();
        for word in words {
            undefines.push_str("#undef ");
            undefines.push_str(word);
            undefines.push('\n');
        }
        undefines
    }
}
