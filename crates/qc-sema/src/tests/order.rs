// SPDX-License-Identifier: GPL-3.0-or-later

//! The declarations in compilation order (`order`, `Db::declarations`), what the code generator
//! reads of each file in place of its syntax (ADR-0032, L-111).

use std::fmt::Write as _;
use std::path::PathBuf;

use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use super::FILE;
use crate::db::Db;
use crate::expand::ModuleInput;
use crate::lower::Qualifier;
use crate::order::{
    Body, Declaration, Declarator, Element, Enumeration, FileOrder, FunctionPart, Init, ItemKind,
    Literal, Param, ReaccDef, ReaccFunction, Value, ValueForm,
};

/// A file for [`declarations`] to read: its text, the dialect and the command line it is
/// compiled with. The default is the ordinary case, an empty vanilla file with no option, so a
/// test spells out only the axis it is about.
#[derive(Clone, Copy, Debug, Default)]
struct FileSpec<'a> {
    source: &'a str,
    dialect: Dialect,
    args: &'a [&'a str],
}

/// The factory every fixture here comes from: the declarations of `spec`'s file, analysed
/// alone as one module, as the compiler analyses it.
fn declarations(spec: &FileSpec<'_>) -> FileOrder {
    let mut db = Db::new();
    db.set_dialect(spec.dialect);
    db.set_file(FILE, PathBuf::from("t.qc"), spec.source.as_bytes().to_vec());
    db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new(spec.args),
        ..ModuleInput::default()
    });
    db.declarations(FILE).expect("the module was analysed")
}

/// The declarations of the one FTEQCC file `source`.
fn fte(source: &str) -> FileOrder {
    declarations(&FileSpec {
        source,
        dialect: Dialect::Fteqcc,
        ..FileSpec::default()
    })
}

/// The declarations of the one vanilla file `source`.
fn vanilla(source: &str) -> FileOrder {
    declarations(&FileSpec {
        source,
        ..FileSpec::default()
    })
}

/// The `n`-th item's declaration.
fn declaration(order: &FileOrder, n: usize) -> &Declaration {
    match &order.items[n].kind {
        ItemKind::Declaration(declaration) => declaration,
        other => panic!("item {n} is {other:?}"),
    }
}

/// The only declarator of the `n`-th item's declaration.
fn declarator(order: &FileOrder, n: usize) -> &Declarator {
    let declaration = declaration(order, n);
    assert_eq!(declaration.declarators.len(), 1);
    &declaration.declarators[0]
}

/// The value the `n`-th item's declarator is initialised with.
fn initial(order: &FileOrder, n: usize) -> &Value {
    match &declarator(order, n).init {
        Some(Init::Value(value)) => value,
        other => panic!("item {n} is initialised with {other:?}"),
    }
}

/// The body the `n`-th item's declarator is initialised with.
fn body(order: &FileOrder, n: usize) -> &Body {
    match &declarator(order, n).init {
        Some(Init::Body(body)) => body,
        other => panic!("item {n} is initialised with {other:?}"),
    }
}

/// The value `value` is when it is a literal.
fn literal(value: &Value) -> Option<Literal> {
    match &value.form {
        ValueForm::Literal(text) => text.value.clone(),
        other => panic!("{other:?} is no literal"),
    }
}

/// The text of each parameter of `params`, `None` for one with no name.
fn texts(params: &[Param]) -> Vec<Option<&str>> {
    params
        .iter()
        .map(|param| match param {
            Param::Named(name) => Some(name.text.as_str()),
            Param::Unnamed(_) => None,
        })
        .collect()
}

// spec QC-11.1: a file is a sequence of declarations, read in the order it writes them, each
// name at the span of its token
#[test]
fn the_declarations_are_in_the_order_the_file_writes_them() {
    let source = "float a, b;\nvoid() f = {};\nfloat c = 1;\n";
    let order = vanilla(source);
    assert_eq!(order.items.len(), 3);
    let names: Vec<&str> = order
        .items
        .iter()
        .flat_map(|item| match &item.kind {
            ItemKind::Declaration(declaration) => declaration
                .declarators
                .iter()
                .filter_map(|d| d.name.as_ref().map(|name| name.text.as_str()))
                .collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["a", "b", "f", "c"]);
    let c = declarator(&order, 2).name.as_ref().unwrap();
    assert_eq!(source.get(c.span.range()), Some("c"));
    assert_eq!(order.items[0].span.end, source.find('\n').unwrap());
    assert!(matches!(declarator(&order, 1).init, Some(Init::Body(_))));
}

// spec QC-11.1: an empty file has no declarations; QC-24.5: a file's parse errors are kept for
// the compiler to stop on
#[test]
fn an_empty_file_has_no_declarations() {
    assert_eq!(vanilla("").items, []);
    let broken = vanilla("float a = ;\n");
    assert!(!broken.diagnostics.is_empty());
}

// spec QC-4.1: a number is the float the lexer reads; QC-5.1: a vector its three floats;
// QC-6.2: a string its bytes, `\n` one LF
#[test]
fn literals_are_what_the_lexer_reads() {
    let order = vanilla("float a = 1.5;\nvector v = '1 2 3';\nstring s = \"x\\ny\";\n");
    assert_eq!(literal(initial(&order, 0)), Some(Literal::Float(1.5)));
    assert_eq!(
        literal(initial(&order, 1)),
        Some(Literal::Vector([1.0, 2.0, 3.0]))
    );
    assert_eq!(
        literal(initial(&order, 2)),
        Some(Literal::String(b"x\ny".to_vec()))
    );
    let ValueForm::Literal(text) = &initial(&order, 0).form else {
        panic!("no literal");
    };
    assert_eq!(text.text, "1.5");
}

// spec FTEF-16.8: a string's adjacent parts are one string
#[test]
fn adjacent_strings_are_one() {
    let order = fte("string s = \"a\" \"b\";\n");
    assert_eq!(
        literal(initial(&order, 0)),
        Some(Literal::String(b"ab".to_vec()))
    );
}

// spec FTEF-14.81: a part of a string that is `__FUNC__` is marked, and outside a function is
// "<NO FUNCTION>"; FTEF-14.82: so is the name `__FUNC__` itself under FTEQCC
#[test]
fn func_outside_a_function_is_no_function() {
    let order = fte("string s = \"in \" __FUNC__;\nstring t = __FUNC__;\nstring u = \"x\";\n");
    let ValueForm::Literal(text) = &initial(&order, 0).form else {
        panic!("no literal");
    };
    assert_eq!(text.function_part, FunctionPart::Present);
    assert_eq!(
        text.value,
        Some(Literal::String(b"in <NO FUNCTION>".to_vec()))
    );
    let ValueForm::Name { name, literal } = &initial(&order, 1).form else {
        panic!("no name");
    };
    assert_eq!(name.as_ref().unwrap().text, "__FUNC__");
    assert_eq!(literal, &Some(Literal::String(b"<NO FUNCTION>".to_vec())));
    let ValueForm::Literal(plain) = &initial(&order, 2).form else {
        panic!("no literal");
    };
    assert_eq!(plain.function_part, FunctionPart::Absent);
}

// spec FTEF-14.82: under id's `qcc` `__FUNC__` is a name like any other
#[test]
fn func_is_a_plain_name_in_vanilla() {
    let order = vanilla("string t = __FUNC__;\n");
    let ValueForm::Name { literal, .. } = &initial(&order, 0).form else {
        panic!("no name");
    };
    assert_eq!(literal, &None);
}

// spec FTEF-32.22: `_("...")` of one value is a translation; a cast keeps its operand, and any
// other expression is no value read without statements
#[test]
fn translations_casts_and_other_values() {
    let order = fte(
        "string s = _(\"hi\");\nstring t = _(\"a\", \"b\");\nfloat f = (float)2;\n\
         float g = 1 + 2;\n",
    );
    let ValueForm::Translate(only) = &initial(&order, 0).form else {
        panic!("no translation");
    };
    assert_eq!(literal(only), Some(Literal::String(b"hi".to_vec())));
    assert_eq!(initial(&order, 1).form, ValueForm::Other);
    let ValueForm::Cast(Some(operand)) = &initial(&order, 2).form else {
        panic!("no cast");
    };
    assert_eq!(literal(operand), Some(Literal::Float(2.0)));
    assert_eq!(initial(&order, 3).form, ValueForm::Other);
}

// spec FTE-18.7: each parameter's default value, from the declarator's own list or its type's,
// and none for a parameter without one
#[test]
fn defaults_come_from_either_list() {
    let order = fte("void(float a, float b = 2) f;\nvoid f2(float a = 1, float b);\nfloat x;\n");
    let defaults = declarator(&order, 0).defaults.as_ref().unwrap();
    assert_eq!(defaults.len(), 2);
    assert!(defaults[0].is_none());
    assert_eq!(
        literal(defaults[1].as_ref().unwrap()),
        Some(Literal::Float(2.0))
    );
    let own = declarator(&order, 1).defaults.as_ref().unwrap();
    assert_eq!(literal(own[0].as_ref().unwrap()), Some(Literal::Float(1.0)));
    assert!(own[1].is_none());
    assert_eq!(declarator(&order, 2).defaults, None);
}

// spec QC-13.11: under id's `qcc` a body's parameters are named as `pr_parm_names` holds them, a
// later parameter's type writing over an earlier name; FTE-17.1: under FTEQCC each by its own
// name, from the list after the declarator's name
#[test]
fn parameters_are_named_by_the_dialect() {
    let order = vanilla("void(float x, void(float y, float z) g) f = {};\n");
    assert_eq!(
        texts(declarator(&order, 0).params.as_ref().unwrap()),
        [Some("y"), Some("g")]
    );
    let order = fte("void(float x, void(float y, float z) g) f = {};\nfloat h(float p) {};\n");
    assert_eq!(
        texts(declarator(&order, 0).params.as_ref().unwrap()),
        [Some("x"), Some("g")]
    );
    assert_eq!(
        texts(declarator(&order, 1).params.as_ref().unwrap()),
        [Some("p")]
    );
}

// spec FTEF-19.93: an unnamed parameter is given at the span of its type, where the model
// declares it
#[test]
fn an_unnamed_parameter_is_given_at_its_type() {
    let text = "float h(float, float p) {};\n";
    let order = fte(text);
    let params = declarator(&order, 0).params.as_ref().unwrap();
    assert_eq!(texts(params), [None, Some("p")]);
    let Some(Param::Unnamed(span)) = params.first() else {
        panic!("{params:?}");
    };
    assert_eq!(text.get(span.start..span.end), Some("float"));
}

// spec FTEF-7.5: a definition of a typedef'd function type writes no parameter list of its own
#[test]
fn a_typedefd_function_has_no_list_of_its_own() {
    let order = fte("typedef void(float x) fn_t;\nfn_t f = {};\n");
    assert_eq!(declarator(&order, 1).params, None);
}

// spec FTE-13.16: the literals an array's size writes, in order
#[test]
fn array_sizes_give_their_literals() {
    let order = fte("float a[2 + 3];\nfloat b;\n");
    let sizes: Vec<Option<Literal>> = declarator(&order, 0)
        .size_literals
        .iter()
        .map(literal)
        .collect();
    assert_eq!(
        sizes,
        [Some(Literal::Float(2.0)), Some(Literal::Float(3.0))]
    );
    assert_eq!(declarator(&order, 1).size_literals, []);
}

// spec QC-13.3: `#n` is builtin `n`; FTE-17.5: a builtin bound by name has no number;
// FTE-23.17: its engine name is kept
#[test]
fn builtins_give_their_number_and_engine_name() {
    let order = fte("void() a = #7;\nvoid() b = #0:engine_b;\nvoid() c = #\"name_c\";\n");
    let builtin = |n: usize| match &declarator(&order, n).init {
        Some(Init::Builtin(builtin)) => builtin.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(builtin(0).number.unwrap().value, Some(7));
    assert_eq!(builtin(0).engine_name, None);
    assert_eq!(builtin(1).engine_name.as_deref(), Some("engine_b"));
    assert_eq!(builtin(2).number, None);
    assert_eq!(builtin(2).engine_name.as_deref(), Some("name_c"));
}

// spec FTEF-15.5: the qualifiers before a declaration's type are kept, `wrap` and `weak` among
// them
#[test]
fn qualifiers_are_kept() {
    let order = fte("void() f;\nweak void() f = {};\nwrap void() f = {};\n");
    assert_eq!(declaration(&order, 1).qualifiers, [Qualifier::Weak]);
    assert_eq!(declaration(&order, 2).qualifiers, [Qualifier::Wrap]);
    assert_eq!(declaration(&order, 0).qualifiers, []);
}

// spec FTE-15.5: an enum's items, and a typedef's enum's, in order; FTEF-8.9: an enum a
// declaration's type writes is read with the declaration
#[test]
fn enums_give_their_items() {
    let order = fte("enum { A, B };\ntypedef enum { C } e_t;\n\
         void(enumflags:float { D, E } x) f;\n");
    let items = |enumeration: &Enumeration| match enumeration {
        Enumeration::Items(items) => items
            .iter()
            .map(|item| item.name.as_ref().unwrap().text.clone())
            .collect::<Vec<_>>(),
        Enumeration::Declared(span) => panic!("declared at {span:?}"),
    };
    let ItemKind::Enumerations(plain) = &order.items[0].kind else {
        panic!("no enum");
    };
    assert_eq!(plain.iter().map(items).collect::<Vec<_>>(), [["A", "B"]]);
    let ItemKind::Enumerations(typedef) = &order.items[1].kind else {
        panic!("no typedef");
    };
    assert_eq!(typedef.iter().map(items).collect::<Vec<_>>(), [["C"]]);
    let nested = &declaration(&order, 2).enumerations;
    assert_eq!(nested.iter().map(items).collect::<Vec<_>>(), [["D", "E"]]);
}

// spec FTE-14.7: braces give their elements in order, inner braces as braces; FTEF-19.64:
// designated braces name the member of each
#[test]
fn aggregates_give_their_elements() {
    let order = fte(
        "struct s_t { float x; float y; };\nfloat a[2] = { 1, 2 };\n\
         s_t b = { .y = 1, .x = 2 };\ns_t c[1] = { { 3, 4 } };\n",
    );
    let aggregate = |n: usize| match &declarator(&order, n).init {
        Some(Init::Aggregate(aggregate)) => aggregate.clone(),
        other => panic!("{other:?}"),
    };
    let a = aggregate(1);
    assert_eq!(a.elements.len(), 2);
    assert!(a.designated.is_empty());
    assert!(matches!(&a.elements[0], Element::Value(v) if literal(v) == Some(Literal::Float(1.0))));
    assert_eq!(aggregate(2).designated, ["y", "x"]);
    let c = aggregate(3);
    assert!(matches!(&c.elements[0], Element::Braces(inner) if inner.elements.len() == 2));
}

// spec FTEF-32.16: a body's own locals, those of a nested function left to its own body, each
// by where its name starts; FTEF-18.2: the records it and its nested functions take
#[test]
fn a_body_gives_its_locals_and_records() {
    let source = "void() f = {\nlocal float a;\nstatic float b = 2;\n\
                  if (b) { local float d; }\nvoid() g = { local float c; };\n};\n";
    let order = fte(source);
    let body = body(&order, 0);
    let at = |name: &str| source.find(&format!(" {name}")).unwrap() + 1;
    assert_eq!(body.locals, [at("a"), at("b"), at("d"), at("g")]);
    assert!(!body.declarators.contains_key(&at("c")));
    assert_eq!(body.records, 2);
    let b = &body.declarators[&at("b")];
    assert!(matches!(&b.init, Some(Init::Value(v)) if literal(v) == Some(Literal::Float(2.0))));
    let Some(Init::Body(nested)) = &body.declarators[&at("g")].init else {
        panic!("g has no body");
    };
    assert_eq!(nested.records, 1);
    assert_eq!(nested.locals, [at("c")]);
    assert!(nested.declarators.contains_key(&at("c")));
}

// spec FTEF-32.16: each nested function's locals are its own body's alone, so a function nested
// `DEPTH` deep is built once, at its own level, not again in every body around it
#[test]
fn nested_bodies_hold_only_their_own_locals() {
    const DEPTH: usize = 24;
    let mut source = String::new();
    for level in 0..DEPTH {
        writeln!(source, "void() f{level} = {{").unwrap();
    }
    source.push_str(&"};\n".repeat(DEPTH));
    let order = fte(&source);
    let mut body = body(&order, 0);
    let mut levels = 1;
    while let Some(declarator) = body.declarators.values().next() {
        assert_eq!(
            body.declarators.len(),
            1,
            "level {levels} holds another's locals"
        );
        assert_eq!(body.locals.len(), 1);
        let Some(Init::Body(nested)) = &declarator.init else {
            panic!("level {levels}'s local has no body");
        };
        body = nested;
        levels += 1;
    }
    assert_eq!(levels, DEPTH);
}

// spec FTEF-32.12: the default of the first `autocvar(NAME, default)` call of each `NAME`
#[test]
fn a_body_gives_the_first_autocvar_default() {
    let order = fte("float(float n, float d) autocvar = #0;\n\
         void() f = { autocvar(speed, 2); autocvar(speed, 3); autocvar(gravity, 4); };\n");
    let body = body(&order, 1);
    assert_eq!(literal(&body.autocvars["speed"]), Some(Literal::Float(2.0)));
    assert_eq!(
        literal(&body.autocvars["gravity"]),
        Some(Literal::Float(4.0))
    );
    assert_eq!(body.autocvars.len(), 2);
}

// spec FTEF-35.7: reacc's `function NAME(...)` is its own item, `#N` the record's `-N` and
// `external N` its `N`; FTEF-35.4: a `var` block's numbers are its words, and a `function`
// block's names its definitions; FTEF-35.5: `objdata` and an `objdata` block's fields are
// definitions
#[test]
fn reacc_items() {
    let order = declarations(&FileSpec {
        source: "void() main = {};
var a : real = 3;
var v : vector = [1 2 3];
                 float function bt(x : float); #7
void function ex(); external 12;
function think;
objdata
health : real;
objdata
",
        dialect: Dialect::Fteqcc,
        args: &["-Facc"],
    });
    let defs: Vec<&ReaccDef> = order
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::ReaccDef(def) => Some(def),
            _ => None,
        })
        .collect();
    let words = |name: &str| {
        defs.iter()
            .find(|def| def.name.text == name)
            .unwrap()
            .words
            .clone()
    };
    let names: Vec<&str> = defs.iter().map(|def| def.name.text.as_str()).collect();
    assert_eq!(names, ["a", "v", "think", "objdata", "health", "objdata"]);
    assert_eq!(words("a"), [3.0_f32.to_bits()]);
    assert_eq!(
        words("v"),
        [1.0_f32.to_bits(), 2.0_f32.to_bits(), 3.0_f32.to_bits()]
    );
    let functions: Vec<&ReaccFunction> = order
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::ReaccFunction(function) => Some(function),
            _ => None,
        })
        .collect();
    let first = |n: usize| functions[n].first_statement.unwrap().value;
    assert_eq!(functions.len(), 2);
    assert_eq!(first(0), Some(-7));
    assert_eq!(first(1), Some(12));
}
