// SPDX-License-Identifier: GPL-3.0-or-later

//! Semantic types.
//!
//! Implements QC-10 of `docs/spec/language.md`: the five simple types, field types, and
//! function types, and the structural equality `qcc`'s `PR_FindType` gives them (QC-10.10).
//! A [`Type`] is a small, cloneable, hashable value, so the resolver compares two types by
//! value. Field and function types nest an inner [`Type`] in an [`std::rc::Rc`] so that a
//! deeply nested type stays cheap to clone.

use std::rc::Rc;

use crate::{Immediate, ImmediateKind};

use crate::symbol::DefKind;

use crate::check::fold::c_g;

use qc_syntax::ast::{self, AstNode as _};
use qc_syntax::c_scalar::{CContext, CScalar, CWords};

#[cfg(test)]
thread_local! {
    /// How many times [`Type::from_ast`] has run on this thread, for the tests that show
    /// lowering is linear in a type's size.
    pub(crate) static FROM_AST_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A QuakeC type (QC-10).
///
/// Two values are equal exactly when `qcc` would intern them as one type (QC-10.10):
/// function and field types compare structurally, parameter names excluded (QC-10.3).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// A type the parser left out or that did not resolve.
    Unknown,
    /// One of the five simple types (QC-10.1).
    Simple(SimpleType),
    /// `.T`, a field holding a `T` (QC-10.2).
    Field(Rc<Type>),
    /// `T(params)`, a function (QC-10.3).
    Function(Rc<FunctionType>),
    /// An FTEQCC type named by a word that is not one of the five: a class, struct, union,
    /// typedef, enum or accessor a program defines, as written, or the C scalar C type words
    /// such as `int` make, by the name FTEQCC registers it with (`__int32`, FTEF-2, FTEF-7.2,
    /// FTEF-20.9).
    Named(Rc<str>),
    /// An FTEQCC pointer `T *` (FTEF-4.1).
    Pointer(Rc<Type>),
}

/// The five simple types (QC-10.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimpleType {
    /// `void`, one word (QC-10.7).
    Void,
    /// `float`, one word.
    Float,
    /// `vector`, three floats (QC-10.1).
    Vector,
    /// `string`, one word.
    String,
    /// `entity`, one word.
    Entity,
}

/// What FTEQCC's `QCC_PR_ParseType` and `QCC_PR_ParseFunctionType` read at a token besides
/// the type's own words: the keywords and `ILP32` the C type words are read with (FTEF-20.9),
/// and whether `qcfuncs` is on (FTEF-21.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TypeContext {
    /// What the loop over C type words reads.
    pub words: CContext,
    /// Whether `qcfuncs` is on: off, `()` is variadic, a first parameter with no type an
    /// `__int32`, and an array parameter a pointer.
    pub qcfuncs: bool,
    /// How a function type read here passes its variadic floats (FTEF-21.37).
    pub varargs: VarargFloats,
}

impl Default for TypeContext {
    /// FTEQCC's defaults: the default keywords, `ILP32` off and `qcfuncs` on.
    fn default() -> Self {
        Self {
            words: CContext::default(),
            qcfuncs: true,
            varargs: VarargFloats::Floats,
        }
    }
}

/// A function type: a return type, parameter types and whether it is variadic (QC-10.3).
///
/// Parameter names are not part of the type (QC-10.3): two function types with different
/// parameter names are equal (QC-10.10). FTEQCC's messages print them, so they are kept beside
/// the types as [`ParamLabels`], which no comparison reads.
#[derive(Clone, Debug)]
pub struct FunctionType {
    /// The return type: a simple type in vanilla (QC-10.3), any type in FTEQCC (FTEF-15.2).
    pub ret: Type,
    /// The parameter types, in order.
    pub params: Vec<Type>,
    /// Whether the parameter list is `(...)` (QC-10.4).
    pub variadic: bool,
    /// How each parameter is written, for messages only.
    pub labels: ParamLabels,
    /// How a float passed past the parameters is passed (FTEF-21.37), which `typecmp` does
    /// not compare.
    pub varargs: VarargFloats,
    /// Whether the variadic arguments' count is passed, `...NAME` (FTEF-32.35), which
    /// `typecmp` does not compare.
    pub count: VarargCount,
}

impl PartialEq for FunctionType {
    /// `typecmp`'s parts: the return type, the parameters and whether it is variadic.
    fn eq(&self, other: &Self) -> bool {
        self.ret == other.ret && self.params == other.params && self.variadic == other.variadic
    }
}

impl Eq for FunctionType {}

impl std::hash::Hash for FunctionType {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.ret.hash(state);
        self.params.hash(state);
        self.variadic.hash(state);
    }
}

/// How a function type passes a float among its variadic arguments, FTEQCC's `vargtodouble`
/// (FTEF-21.37): `ftype->vargtodouble = !flag_qcfuncs && flag_assume_double;` where the type's
/// parameters end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VarargFloats {
    /// As a float.
    #[default]
    Floats,
    /// Converted to a double, as C promotes it.
    Doubles,
}

/// Whether a call passes a variadic function the number of its arguments, FTEQCC's
/// `vargcount` (FTEF-32.35): set by a name after `...`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VarargCount {
    /// No count is passed.
    #[default]
    Uncounted,
    /// The count is stored to `__va_count` before the call.
    Counted,
}

/// Which way a parameter's value passes between a call and the function, FTEQCC's
/// `params[i].out` (FTEF-32.24).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Passing {
    /// Into the function only: no mark, or `__in`.
    #[default]
    In,
    /// In and back out: `__inout`, or `&` after the type.
    InOut,
    /// Out only, `__out`: a call passes nothing for it.
    Out,
}

impl Passing {
    /// The passing the parameter `param` is written with, `words` its qualifiers' words with
    /// their leading underscores off, in lower case.
    pub(crate) fn of(words: &[String], param: &ast::Param) -> Self {
        let by_reference = param
            .syntax()
            .child_tokens()
            .any(|t| t.kind() == qc_syntax::SyntaxKind::Amp);
        if words.iter().any(|w| w == "out") {
            Self::Out
        } else if by_reference || words.iter().any(|w| w == "inout") {
            Self::InOut
        } else {
            Self::In
        }
    }

    /// Whether the function's value of it is stored back after a call.
    #[must_use]
    pub const fn comes_back(self) -> bool {
        matches!(self, Self::InOut | Self::Out)
    }
}

/// How a parameter is written: its name, its `optional` and out marks and its default value as
/// FTEQCC's `TypeName` prints them (FTEF-24.7).
#[derive(Clone, Debug, Default)]
pub struct ParamLabel {
    /// Its name.
    pub name: Option<String>,
    /// Whether `optional` marks it.
    pub optional: bool,
    /// Which way its value passes, by its `__out`, `__inout` or `&` mark.
    pub passing: Passing,
    /// Its default value as `QCC_VarAtOffset` prints it.
    pub default: Option<String>,
    /// Its default value's constant, `defltvalue`, when it is a number or a null the type
    /// alone tells the words of: what a call through a value of the type passes for an
    /// argument left out (FTEF-32.30).
    pub default_value: Option<Immediate>,
}

/// The parameters' labels of a function type; equal to any other, so they never tell two
/// types apart.
#[derive(Clone, Debug, Default)]
pub struct ParamLabels(pub Rc<[ParamLabel]>);

impl PartialEq for ParamLabels {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for ParamLabels {}

impl std::hash::Hash for ParamLabels {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

impl Type {
    /// GMQ-33.6: GMQCC's `ast_type_to_string` of a value of this type: a simple type's
    /// `type_name`, `.` and a field's type, `*(` a pointer's `)`, and a function's return type
    /// and its parameters' types in parentheses, `, ` between.
    #[must_use]
    pub fn gmqcc_name(&self) -> String {
        match self {
            Self::Simple(simple) => match simple {
                SimpleType::Void => "void",
                SimpleType::Float => "float",
                SimpleType::Vector => "vector",
                SimpleType::String => "string",
                SimpleType::Entity => "entity",
            }
            .to_owned(),
            Self::Field(inner) => format!(".{}", inner.gmqcc_name()),
            Self::Pointer(inner) => format!("*({})", inner.gmqcc_name()),
            Self::Function(function) => {
                let params: Vec<String> = function.params.iter().map(Self::gmqcc_name).collect();
                format!("{}({})", function.ret.gmqcc_name(), params.join(", "))
            }
            Self::Named(name) if name.as_ref() == "__variant" => "(variant)".to_owned(),
            Self::Named(name) => name.to_string(),
            Self::Unknown => "(null)".to_owned(),
        }
    }

    /// FTE-18.9: whether a parameter of the type is a variant or a field of one, which an
    /// argument is stored to by three words, its `size`.
    #[must_use]
    pub fn is_variant_parameter(&self) -> bool {
        let held = match self {
            Type::Field(inner) => inner.as_ref(),
            other => other,
        };
        matches!(held, Type::Named(name) if &**name == "__variant")
    }

    /// The type of a function returning `ret` and taking `params`, not variadic, with no
    /// parameter labels.
    #[must_use]
    pub fn function(ret: Self, params: Vec<Self>) -> Self {
        Self::Function(Rc::new(FunctionType {
            ret,
            params,
            variadic: false,
            labels: ParamLabels::default(),
            varargs: VarargFloats::Floats,
            count: VarargCount::Uncounted,
        }))
    }

    /// The type `void()`.
    #[must_use]
    pub(crate) fn void_function() -> Self {
        Self::function(Self::Simple(SimpleType::Void), Vec::new())
    }

    /// The type of each component of a definition of this type: `float` for a `vector`,
    /// `.float` for a `.vector` field (QC-11.7); `None` for any other type.
    pub(crate) fn component(&self) -> Option<Self> {
        match self {
            Self::Simple(SimpleType::Vector) => Some(Self::Simple(SimpleType::Float)),
            Self::Field(inner) if **inner == Self::Simple(SimpleType::Vector) => {
                Some(Self::Field(Rc::new(Self::Simple(SimpleType::Float))))
            }
            Self::Unknown
            | Self::Simple(_)
            | Self::Field(_)
            | Self::Function(_)
            | Self::Named(_)
            | Self::Pointer(_) => None,
        }
    }

    /// The kind a top-level declaration of this type resolves to (QC-11.8, QC-11.9).
    pub(crate) fn top_level_kind(&self) -> DefKind {
        if self.is_function() {
            DefKind::Function
        } else if self.is_field() {
            DefKind::Field
        } else {
            DefKind::Global
        }
    }

    /// Whether a redeclaration of type `ty` matches an earlier one of this type under `qcc`
    /// (QC-11.5): equal and not variadic, which is never the same as another (QC-10.10), or
    /// either unknown.
    pub(crate) fn redeclares_in_qcc(&self, ty: &Self) -> bool {
        (self == ty && !self.holds_variadic()) || *self == Self::Unknown || *ty == Self::Unknown
    }

    /// Whether this type is, or holds, a variadic function type, which id's `PR_FindType` never
    /// finds again, so that no other type is ever the same as it (QC-10.10).
    #[must_use]
    pub(crate) fn holds_variadic(&self) -> bool {
        match self {
            Type::Function(func) => {
                func.variadic
                    || func.ret.holds_variadic()
                    || func.params.iter().any(Type::holds_variadic)
            }
            Type::Field(inner) | Type::Pointer(inner) => inner.holds_variadic(),
            Type::Simple(_) | Type::Named(_) | Type::Unknown => false,
        }
    }

    /// The number of words a value of this type occupies (`QC_TYPE_SIZE`, QC-10.1).
    ///
    /// A vector is three words; every other type, [`Type::Unknown`] included, is one.
    #[must_use]
    pub(crate) fn word_size(&self) -> u32 {
        match self {
            Self::Simple(SimpleType::Vector) => 3,
            Self::Unknown
            | Self::Simple(_)
            | Self::Field(_)
            | Self::Function(_)
            | Self::Named(_)
            | Self::Pointer(_) => 1,
        }
    }

    /// Whether this is a function type (QC-11.8: a global of function type is a function).
    #[must_use]
    pub fn is_function(&self) -> bool {
        matches!(self, Self::Function(_))
    }

    /// Whether this is a field type (QC-11.9: fields can only be global).
    #[must_use]
    pub(crate) fn is_field(&self) -> bool {
        matches!(self, Self::Field(_))
    }

    /// The named types it holds, itself or through a field, a pointer or a function's return
    /// and parameters, in order.
    pub(crate) fn named_types(&self) -> Vec<&str> {
        match self {
            Self::Named(name) => vec![name],
            Self::Field(inner) | Self::Pointer(inner) => inner.named_types(),
            Self::Function(func) => std::iter::once(&func.ret)
                .chain(&func.params)
                .flat_map(Self::named_types)
                .collect(),
            Self::Simple(_) | Self::Unknown => Vec::new(),
        }
    }

    /// The class or other type a value of this type names, through one pointer: `Named` or
    /// `Pointer(Named)` (FTEF-17.3).
    #[must_use]
    pub(crate) fn type_name(&self) -> Option<&str> {
        match self {
            Self::Named(name) => Some(name),
            Self::Pointer(inner) => inner.type_name(),
            Self::Unknown | Self::Simple(_) | Self::Field(_) | Self::Function(_) => None,
        }
    }

    /// Lowers a syntactic [`ast::Type`] to a semantic [`Type`].
    ///
    /// A missing or malformed part becomes [`Type::Unknown`], since the parser never fails
    /// and may hand back a partial type (QCD-1.4). `..float` nests field types (QC-10.2). An
    /// FTEQCC type word that is not one of the five is [`Type::Named`] (FTEF-2, FTEF-7.2): C
    /// type words read as the parser read them, with the keywords and `ILP32` `context` gives
    /// at the type's offset (FTEF-20.9), name the scalar they make; a parameter list is read
    /// with the `qcfuncs` it gives (FTEF-21.8).
    #[must_use]
    pub(crate) fn from_ast(ty: &ast::Type, context: &dyn Fn(usize) -> TypeContext) -> Self {
        #[cfg(test)]
        FROM_AST_CALLS.with(|calls| calls.set(calls.get().saturating_add(1)));
        match ty {
            ast::Type::Simple(simple) => match simple.kind() {
                Some(k) => Self::Simple(SimpleType::from_ast(k)),
                None => {
                    let text = simple.text();
                    if text.is_empty() {
                        Self::Unknown
                    } else {
                        Self::named(&text, context(simple.syntax().span().start).words)
                    }
                }
            },
            ast::Type::Field(field) => {
                let inner = field
                    .inner()
                    .map_or(Self::Unknown, |t| Self::from_ast(&t, context));
                Self::Field(Rc::new(inner))
            }
            ast::Type::Pointer(pointer) => {
                let inner = pointer
                    .inner()
                    .map_or(Self::Unknown, |t| Self::from_ast(&t, context));
                Self::Pointer(Rc::new(inner))
            }
            ast::Type::Function(func) => {
                let ret = func
                    .return_type()
                    .map_or(Self::Simple(SimpleType::Void), |r| {
                        Self::from_ast(&r, context)
                    });
                func.params().map_or_else(
                    || Self::function(ret.clone(), Vec::new()),
                    |list| Self::function_of(ret.clone(), &list, context),
                )
            }
        }
    }

    /// The function type returning `ret` with the parameters of `list`, read with `context`:
    /// variadic when the list is, or, with `qcfuncs` off after its `)`, when it is `()`
    /// (`if (!flag_qcfuncs) ftype->vargs = true; //'void name()' is vargs/undefined in C89`,
    /// FTEF-21.8).
    #[must_use]
    pub(crate) fn function_of(
        ret: Self,
        list: &ast::ParamList,
        context: &dyn Fn(usize) -> TypeContext,
    ) -> Self {
        let empty = list.params().next().is_none() && !list.is_variadic();
        let variadic = list.is_variadic() || (empty && !context(list.syntax().span().end).qcfuncs);
        let params = Self::params_of(list, context);
        let labels = Self::labels_of(list, &params);
        Self::Function(Rc::new(FunctionType {
            ret,
            params,
            variadic,
            labels,
            varargs: context(list.syntax().span().end).varargs,
            count: if list.count_name().is_some() {
                VarargCount::Counted
            } else {
                VarargCount::Uncounted
            },
        }))
    }

    /// The type a name of type words `words` makes, read with `context` (FTEF-20.9): the scalar
    /// they make when the loop over C type words takes them all, `type_float` the simple type
    /// and any other by the name FTEQCC registers it with, else the type named as written.
    #[must_use]
    pub fn named(words: &str, context: CContext) -> Self {
        // FTEF-19.54: `QCC_PR_NewType("__int", ev_integer, ...)` and `__uint` are types of
        // their own names.
        if matches!(words, "__int" | "__uint") {
            return Self::Named(Rc::from(words));
        }
        let split = || words.split(' ');
        match CWords::read(split(), context) {
            (taken, Some(c_type)) if taken == split().count() => match c_type.scalar {
                CScalar::Float => Self::Simple(SimpleType::Float),
                scalar => Self::Named(Rc::from(scalar.name())),
            },
            _ => Self::Named(Rc::from(words)),
        }
    }

    /// How each parameter of `list`, of types `params`, is written (FTEF-24.7).
    fn labels_of(list: &ast::ParamList, params: &[Self]) -> ParamLabels {
        let labels: Vec<ParamLabel> = list
            .params()
            .zip(params)
            .map(|(param, ty)| {
                let words: Vec<String> = param
                    .syntax()
                    .children()
                    .filter(|n| n.kind() == qc_syntax::SyntaxKind::Qualifier)
                    .filter_map(|n| {
                        n.child_tokens().find(|t| !t.kind().is_trivia()).map(|t| {
                            t.text_lossless()
                                .trim_start_matches('_')
                                .to_ascii_lowercase()
                        })
                    })
                    .collect();
                ParamLabel {
                    name: param.name().map(|t| t.text_lossless()),
                    optional: words.iter().any(|w| w == "optional"),
                    passing: Passing::of(&words, &param),
                    default: param.default_value().map(|value| ty.default_text(&value)),
                    default_value: param
                        .default_value()
                        .and_then(|value| ty.default_immediate(&value)),
                }
            })
            .collect();
        ParamLabels(labels.into())
    }

    /// The parameter types of a parameter list (QC-10.3). FTEQCC's `(void)`, one `void` with no
    /// name, has none (FTEF-15.3).
    ///
    /// Each parameter's type is lowered once, so lowering a type is linear in its size: a
    /// parameter that is itself a function type would otherwise be lowered again at every
    /// level of nesting.
    #[must_use]
    pub(crate) fn params_of(
        list: &ast::ParamList,
        context: &dyn Fn(usize) -> TypeContext,
    ) -> Vec<Self> {
        let params: Vec<ast::Param> = list.params().collect();
        let types: Vec<Self> = params.iter().map(|p| Self::param_of(p, context)).collect();
        if let ([only], [ty]) = (params.as_slice(), types.as_slice())
            && only.name().is_none()
            && *ty == Self::Simple(SimpleType::Void)
        {
            return Vec::new();
        }
        types
    }

    /// A parameter's type, read with `context` (FTEF-15.3, FTEF-21.8): its type, or with
    /// `qcfuncs` off, for one that has none, `__int32` (`if (!flag_qcfuncs) t = type_integer;
    /// //c89 assumes int.`); a pointer for an unsized array (`//length omitted. just treat it as
    /// a pointer...?`), and for a sized one with `qcfuncs` off (`just turn it into a pointer and
    /// ditch the top-level size. C style.`).
    fn param_of(param: &ast::Param, context: &dyn Fn(usize) -> TypeContext) -> Self {
        let at = param.syntax().span().start;
        let qcfuncs = context(at).qcfuncs;
        let ty = match param.ty() {
            Some(t) => Self::from_ast(&t, context),
            None if !qcfuncs => Self::Named(Rc::from(CScalar::Integer.name())),
            None => Self::Unknown,
        };
        match param.array_suffixes().first() {
            Some(suffix) if suffix.is_empty() || !qcfuncs => Self::Pointer(Rc::new(ty)),
            Some(_) | None => ty,
        }
    }

    /// The constant a parameter of this type is given by the default `value`: a float's or an
    /// integer's number, and a null for any type (`__NULL__`, `0`); `None` for any other value.
    fn default_immediate(&self, value: &ast::Expr) -> Option<Immediate> {
        let written = String::from_utf8_lossy(&value.syntax().text())
            .trim()
            .to_owned();
        let integer = |word: u32| Immediate {
            kind: ImmediateKind::Integer,
            words: [word, 0, 0],
        };
        if written == "__NULL__" {
            return Some(integer(0));
        }
        let digits = written.trim_end_matches(['f', 'i']);
        match self {
            Type::Simple(SimpleType::Float) => {
                let number: f32 = digits.parse().ok()?;
                Some(Immediate {
                    kind: ImmediateKind::Float,
                    words: [number.to_bits(), 0, 0],
                })
            }
            Type::Named(name) if matches!(&**name, "__int32" | "__int" | "int" | "integer") => {
                let number: i32 = digits.parse().ok()?;
                Some(integer(u32::from_ne_bytes(number.to_ne_bytes())))
            }
            _ => (digits.parse::<f32>().ok()? == 0.0).then(|| integer(0)),
        }
    }

    /// A default value as `QCC_VarAtOffset` prints the constant it is once cast to
    /// this type (FTEF-24.7): a float `%gf`, a double `%gd`, an `int` `%#xi`, a `uint` `%#xu`, a
    /// 64-bit integer `%#xill` or `%#xull` (`0` for zero), a vector `'%g %g %g'`, a string quoted;
    /// any other expression as written.
    fn default_text(&self, value: &ast::Expr) -> String {
        let written = String::from_utf8_lossy(&value.syntax().text())
            .trim()
            .to_owned();
        let number = |text: &str| -> Option<f64> {
            let text = text.trim();
            let (negative, digits) = match text.strip_prefix('-') {
                Some(rest) => (true, rest.trim()),
                None => (false, text),
            };
            let parsed: f64 = digits
                .trim_end_matches(['f', 'i', 'd', 'u', 'l'])
                .parse()
                .ok()?;
            Some(if negative { -parsed } else { parsed })
        };
        // The integer the constant is, its bits as C's `%#x` prints them in `bits` bits.
        let hex = |bits: u32, suffix: &str| {
            let negative = written.trim_start().starts_with('-');
            let digits = written
                .trim()
                .trim_start_matches('-')
                .trim()
                .trim_end_matches(['i', 'u', 'l']);
            let parsed = match digits
                .strip_prefix("0x")
                .or_else(|| digits.strip_prefix("0X"))
            {
                Some(hex) => i128::from_str_radix(hex, 16).ok(),
                None => digits.parse::<i128>().ok(),
            };
            parsed
                .map(|v| if negative { v.wrapping_neg() } else { v })
                .and_then(|v| u64::try_from(v.rem_euclid(1_i128 << bits)).ok())
                .map_or_else(
                    || written.clone(),
                    |v| match v {
                        0 => format!("0{suffix}"),
                        v => format!("{v:#x}{suffix}"),
                    },
                )
        };
        match self {
            Type::Simple(SimpleType::Float) => {
                number(&written).map_or_else(|| written.clone(), |v| format!("{}f", c_g(v)))
            }
            Type::Simple(SimpleType::Vector) => {
                let inner = written.trim_matches(['\'', '[', ']']);
                let parts: Option<Vec<f64>> = inner
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|part| !part.is_empty())
                    .map(number)
                    .collect();
                match parts.as_deref() {
                    Some([x, y, z]) => format!("'{} {} {}'", c_g(*x), c_g(*y), c_g(*z)),
                    _ => written,
                }
            }
            Type::Named(_) => match self.fteqcc_scalar() {
                Some(CScalar::Integer) => hex(32, "i"),
                Some(CScalar::Uint) => hex(32, "u"),
                Some(CScalar::Int64) => hex(64, "ill"),
                Some(CScalar::Uint64) => hex(64, "ull"),
                Some(CScalar::Double) => {
                    number(&written).map_or_else(|| written.clone(), |v| format!("{}d", c_g(v)))
                }
                _ => written,
            },
            _ => written,
        }
    }
}

impl SimpleType {
    /// The semantic simple type of an AST simple-type kind.
    #[must_use]
    pub(crate) fn from_ast(kind: ast::SimpleTypeKind) -> Self {
        match kind {
            ast::SimpleTypeKind::Void => Self::Void,
            ast::SimpleTypeKind::Float => Self::Float,
            ast::SimpleTypeKind::Vector => Self::Vector,
            ast::SimpleTypeKind::String => Self::String,
            ast::SimpleTypeKind::Entity => Self::Entity,
        }
    }

    /// The keyword that spells this type.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Void => "void",
            Self::Float => "float",
            Self::Vector => "vector",
            Self::String => "string",
            Self::Entity => "entity",
        }
    }
}
