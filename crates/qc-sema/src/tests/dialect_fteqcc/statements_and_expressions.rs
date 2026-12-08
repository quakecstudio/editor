// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-16 Statements and expressions: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-16.

use qc_diag::Code;

use crate::symbol::DefId;
use crate::tests::fixtures::dialect_full::{CLASSES, defs_named, targets};
use crate::tests::fixtures::members::{member, target_of};
use crate::tests::fixtures::statements::lined;
use crate::tests::{d, diags, errors, fte_index_of, messages};

// spec FTEF-16.4: `super::member` is the parent's member, `Class::member` the class's, and
// `::name` a global.
#[test]
fn scoped_names_resolve() {
    let index = fte_index_of(CLASSES);
    let helper = defs_named(&index, "Helper")[0];
    assert!(targets(&index, CLASSES, "Helper").contains(&helper));
    let global = fte_index_of("float g;\nvoid() f = { local float g; ::g = 1; };\n");
    assert_eq!(errors(&global), Vec::<Code>::new());
    let unknown = fte_index_of("class A { };\nvoid() f = { A::missing(); };\n");
    assert_eq!(messages(&unknown), ["Unknown value \"A::missing\""]);
    // `super::` in a class whose parent is the entity is not checked.
    let entity_parent =
        fte_index_of("class A { virtual void B(void); };\nvoid A::B(void) { super::B(); };\n");
    assert_eq!(errors(&entity_parent), Vec::<Code>::new());
}

// spec FTEF-16.4: `super::member` is the member of the parent of the function's class, and a
// scope that is no class and names no type is "is not a type" (FTEF-19.33).
#[test]
fn super_names_the_parent_member() {
    let source = "\
class P { virtual void Go(void); };
class Q : P { virtual void Go(void); };
void P::Go(void) { };
void Q::Go(void) { super::Go(); };
void() f = { Nope::thing(); };
";
    let index = fte_index_of(source);
    // FTEF-19.33: the scope of `Scope::name` is read as a type name.
    assert_eq!(messages(&index), ["\"Nope\" is not a type"]);
    let parent = member(&index, "P", "Go");
    assert_eq!(target_of(&index, source, "super::Go", 0), Some(parent));
}

// spec FTEF-16.4: `Scope::name` whose scope is no class, as an enum's, names the global `name`;
// `super::name` that the parent class does not have is "Unknown value".
#[test]
fn a_scope_that_is_no_class_names_a_global() {
    let source = "enum E { RED, GREEN };\n\
                  class P { };\nclass Q : P { nonvirtual void Go(void); };\n\
                  void Q::Go(void) { local float n = E::GREEN; super::missing(); };\n";
    let index = fte_index_of(source);
    assert_eq!(messages(&index), ["Unknown value \"super::missing\""]);
    let green = index
        .defs
        .iter()
        .position(|d| d.name == "GREEN")
        .map(DefId::new)
        .unwrap();
    assert_eq!(target_of(&index, source, "E::GREEN", 0), Some(green));
}

// spec FTEF-16.14: an unknown name that is a keyword in force warns that it is used as a name
// before it is "Unknown value"
#[test]
fn an_unknown_keyword_name() {
    assert_eq!(
        diags("float c;\nvoid() g = { c = local; };\n"),
        [
            d(
                Code::W0221,
                "\"local\" keyword used as variable name - coexisting"
            ),
            d(Code::E0301, "Unknown value \"local\".")
        ]
    );
}

// spec FTEF-16.16: a `case` is a statement of the innermost switch wherever a statement stands:
// the whole body of a switch with no braces, in an `if` inside a switch, and outside any switch
// it is "illegal cases"
#[test]
fn a_case_is_a_statement_of_the_innermost_switch() {
    let messages = |source: &str| -> Vec<String> {
        lined(source)
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let bare = "float a; void() f = {\nswitch ((a < 2))\ncase 0:\nf();\n};\n";
    assert!(
        messages(bare).contains(&"Implicit type mismatch. Needed bool, got float.".to_owned()),
        "{bare}"
    );
    let nested = "float a; void() f = {\nswitch (a) {\ncase 0: if (a) case 1: a = 2;\n}\n};\n";
    assert_eq!(messages(nested), Vec::<String>::new());
    let outside = "float a; void() f = {\nif (a) case 1: a = 2;\n};\n";
    assert_eq!(messages(outside), ["f: function contains illegal cases"]);
}

// spec FTEF-16.15: `(x)` of a name that is no type is the value in parentheses, and what was read
// as the cast's operand follows it
#[test]
fn a_name_in_parentheses_is_its_value() {
    let found = |source: &str| -> Vec<String> {
        diags(&format!(
            "entity self; float x, y; float(float a) f2 = {{ return a; }};\n{source}\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let body = |statement: &str| found(&format!("void() g = {{ {statement} }};"));
    for quiet in [
        "y = (x) - 1;",
        "y = (x) -1;",
        "y = (y) * 2;",
        "y = (f2)(1);",
        "y = (float) 1;",
    ] {
        assert!(body(quiet).is_empty(), "{quiet}");
    }
    assert_eq!(body("y = (x)(1);"), ["not a function"]);
    assert_eq!(
        body("(x)[1] = 2;"),
        ["Statement does not do anything", "expected ;, found ["]
    );
    assert_eq!(body("y = (x) [1];"), ["expected ;, found ["]);
    assert_eq!(
        body("y = (x) 1;"),
        ["Expected punctuation", "expected ;, found 1"]
    );
    assert_eq!(
        body("y = x 1;"),
        ["Expected punctuation", "expected ;, found 1"]
    );
    // FTEQCC stops at the fatal error; this parser goes on to the statement after it.
    assert_eq!(
        body("if (x y) y = 1;").get(..2),
        Some(
            &[
                "Expected punctuation".to_owned(),
                "expected ), found y".to_owned()
            ][..]
        )
    );
    assert_eq!(
        body("y = (x 1);"),
        ["Expected punctuation", "expected ), found 1"]
    );
    assert_eq!(
        body("local float q = (x) y;"),
        [
            "Expected punctuation",
            "Missing semicolon at end of definition",
            "Statement does not do anything"
        ]
    );
    // FTEQCC reports the four in the order it parses; here the parser's three come first and
    // the resolver's "is not constant" after them.
    assert_eq!(
        found("float q = (x) 1;"),
        [
            "Expected punctuation",
            "Missing semicolon at end of definition",
            "\"1\" is not a type",
            "initializer for 'q' is not constant"
        ]
    );
    assert_eq!(
        body("y = (nope) 1;"),
        [
            "Expected punctuation",
            "expected ;, found 1",
            "Unknown value \"nope\"."
        ]
    );
}
