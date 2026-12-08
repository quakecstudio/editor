// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-18 Further statements, terms and frame macros: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-18.

use qc_diag::Code;

use crate::resolve::ModuleIndex;
use crate::tests::fixtures::definitions::fte_codes;
use crate::tests::fixtures::dialect_statements::{
    analysis_errors, coded_messages, listed_analysis,
};
use crate::tests::fixtures::statements::lined;
use crate::tests::{diags, errors, fte_index_of};

// spec FTEF-18.42: two constant frames that are not both single numbers, against the cycle's
// direction, are "Forwards State Cycle with backwards range"; equal frames are not
#[test]
fn a_cycles_named_frames_against_its_direction() {
    let defs = "const float A = 2;\n";
    assert_eq!(
        fte_codes(&format!("{defs}void() g = [++ A .. A] {{}};\n")),
        []
    );
    assert_eq!(
        fte_codes(&format!("{defs}void() g = [-- A .. A] {{}};\n")),
        []
    );
    assert_eq!(
        fte_codes(&format!("{defs}void() g = [++ 3 .. A] {{}};\n")),
        [Code::E0212]
    );
    assert_eq!(
        fte_codes(&format!("{defs}void() g = [-- 1 .. A] {{}};\n")),
        [Code::E0212]
    );
}

/// The names the uses of `index` resolve to, as `name -> definition name`.
fn resolved(index: &ModuleIndex) -> Vec<String> {
    index
        .refs
        .iter()
        .filter_map(|r| index.def(r.def).map(|d| d.name.clone()))
        .collect()
}

// spec FTEF-18.3: the names in a state's frame and next expressions are uses, and a next think written as a name is declared
// spec FTEF-18.43: the frames of a cycle are uses
#[test]
fn state_expressions_resolve() {
    let index = fte_index_of(
        "float BASE = 3;\n.void() th;\nentity self;\n\
         void() a = [BASE + 1, self.th] {};\nvoid() b = [BASE, later] {};\n\
         void() c = [++ BASE .. BASE + 4] {};\nvoid() d = [MISSING, a] {};\nvoid() later = {};\n",
    );
    assert_eq!(
        errors(&index),
        [Code::E0301],
        "{:?}",
        coded_messages(&index)
    );
    assert!(coded_messages(&index)[0].contains("MISSING"));
    let names = resolved(&index);
    assert_eq!(
        names.iter().filter(|n| *n == "BASE").count(),
        4,
        "{names:?}"
    );
    assert!(names.contains(&"later".to_owned()));
    assert!(names.contains(&"th".to_owned()));
}

// spec FTEF-18.5: each expression of a sequence is resolved
// spec FTEF-18.20: so are the sequences of returns, conditions and subscripts
#[test]
fn sequences_resolve() {
    let index = fte_index_of(
        "float x, y;\nfloat() f = { x = 1, y = 2; if (x, y) return x, y; return = x; return y; };\n",
    );
    assert_eq!(
        errors(&index),
        Vec::<Code>::new(),
        "{:?}",
        coded_messages(&index)
    );
    let index = fte_index_of("float() f = { local float x; x = 1, nowhere = 2; return x; };\n");
    assert_eq!(errors(&index), [Code::E0301]);
}

// spec FTEF-18.23: labels and goto name no values
#[test]
fn labels_resolve_nothing() {
    let index =
        fte_index_of("float x;\nvoid() f = { top: x = 1; :again goto top; goto again; };\n");
    assert_eq!(
        errors(&index),
        Vec::<Code>::new(),
        "{:?}",
        coded_messages(&index)
    );
}

// spec FTEF-18.10: both ends of a case range are uses
#[test]
fn case_ranges_resolve() {
    let index = fte_index_of(
        "float LO = 1, HI = 5, x;\nvoid() f = { switch (x) { case LO .. HI: break; case 6 .. TOP: break; } };\n",
    );
    assert_eq!(
        errors(&index),
        [Code::E0301],
        "{:?}",
        coded_messages(&index)
    );
    let names = resolved(&index);
    assert!(names.contains(&"LO".to_owned()) && names.contains(&"HI".to_owned()));
}

// spec FTEF-18.12: the expression sizeof measures is resolved; the type it measures names nothing
#[test]
fn sizeof_operands_resolve() {
    let index = fte_index_of(
        "float x;\nfloat() f = { return sizeof(float) + sizeof(int *) + sizeof x + sizeof(x); };\n",
    );
    assert_eq!(
        errors(&index),
        Vec::<Code>::new(),
        "{:?}",
        coded_messages(&index)
    );
    assert_eq!(resolved(&index).iter().filter(|n| *n == "x").count(), 2);
    let index = fte_index_of("float() f = { return sizeof(nothing); };\n");
    assert_eq!(errors(&index), [Code::E0301]);
}

// spec FTEF-18.23: a C label read through the preprocessor is still a name with its `:` right
// after it, and a name and a `:` written apart are still no label
#[test]
fn c_labels_survive_preprocessing() {
    let label = listed_analysis(
        &[(
            "a.qc",
            "#define ONE 1\nfloat x;\nvoid() f = { top: x = ONE; goto top; };\n",
        )],
        None,
    );
    assert_eq!(analysis_errors(&label), Vec::<Code>::new());
    let apart = listed_analysis(
        &[("a.qc", "float x;\nvoid() f = { top : x = 1; };\n")],
        None,
    );
    assert!(!analysis_errors(&apart).is_empty());
}

// spec FTEF-18.12: `sizeof` of a name reads it as a type when one has the name
#[test]
fn sizeof_a_type_name() {
    let index = |source: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\n{source} float arr[1]; void() g = {{ arr[sizeof(T)] = 1; }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert_eq!(
        index("typedef vector T;"),
        ["(constant) array index out of bounds (0 <= 12 < 1)"]
    );
    assert_eq!(
        index("struct T { float a; vector b; };"),
        ["(constant) array index out of bounds (0 <= 16 < 1)"]
    );
    // A type written with its keyword names no value.
    assert_eq!(
        diags(
            "#pragma target fte\nstruct S { float a; }; S *p; void *q; float arr[1]; void() g = { \
             p = (struct S *)q; arr[sizeof(struct S)] = 1; };\n"
        )
        .into_iter()
        .map(|(_, message)| message)
        .collect::<Vec<_>>(),
        ["(constant) array index out of bounds (0 <= 4 < 1)"]
    );
}

// spec FTEF-18.2: a nested function is a function of its own: its body sees the globals and its
// own parameters, and is checked when it ends, under its empty name
// spec FTEF-34.17: a nested function the outer definition's error does not end is checked
#[test]
fn a_nested_function_is_resolved_and_checked_as_its_own() {
    let source = concat!(
        "float a;\nvoid() f = {\nvoid() h = { return; a = 1; };\nh();\n",
        "float(float p) k = { return p + a; };\nk(1);\n};\n",
    );
    assert_eq!(
        lined(source),
        [(3, ": contains unreachable code (line 3)".to_owned())]
    );
}

// spec FTEF-18.2: the outer function's locals are not names in a nested function's body
#[test]
fn a_nested_function_does_not_see_the_outer_locals() {
    let source = "void() f = { float x; void() h = { x = 1; }; h(); };\n";
    assert_eq!(lined(source), [(1, "Unknown value \"x\".".to_owned())]);
}

// spec FTEF-18.40: a nested function sees the static locals declared before it in the functions
// around it, at any depth, but not one declared after it
#[test]
fn a_nested_function_sees_the_outer_statics_declared_before_it() {
    let before = "void() f = { static float s; void() h = { s = 1; }; h(); };\n";
    assert_eq!(lined(before), []);
    let deeper =
        "void() f = { static float s; void() h = { void() g = { s = 2; }; g(); }; h(); };\n";
    assert_eq!(lined(deeper), []);
    let after = "void() f = { void() h = { s = 1; }; static float s; h(); };\n";
    assert_eq!(lined(after), [(1, "Unknown value \"s\".".to_owned())]);
}

// spec FTEF-18.40: a nested function's own local named as an outer static is that static, a
// nonstatic redeclaration
#[test]
fn a_nested_local_named_as_an_outer_static_redeclares_it() {
    let source = "void() f = { static float s; void() h = { float s; s = 1; }; h(); };\n";
    assert_eq!(
        lined(source),
        [(1, "nonstatic redeclaration of s ignored".to_owned())]
    );
}

// spec FTEF-18.40: a nested function in a member function is read in its class: its members,
// `this` and `self` as the class, whose missing field is named in the class
#[test]
fn a_nested_function_in_a_member_function_sees_its_class() {
    let header = concat!(
        "entity self; .vector origin; void end_sys_fields;\nfloat time;\n",
        "class D { float q; };\nclass C { float m; void() A; void(float x) B; };\n",
        "void(float x) C::B = {};\n",
    );
    let members = format!(
        "{header}void() C::A = {{ static void N(void) {{ m = 2; B(1); this.m = time; }}; N(); }};\n"
    );
    let found = |source: &str| -> Vec<String> {
        lined(source)
            .into_iter()
            .map(|(_, message)| message)
            .filter(|m| !m.contains("not qualified") && !m.contains("'self' used"))
            .collect()
    };
    assert_eq!(found(&members), Vec::<String>::new());
    let other =
        format!("{header}void() C::A = {{ static void N(void) {{ self.q = time; }}; N(); }};\n");
    assert_eq!(found(&other), ["Unknown field \"q\" in class \"C\""]);
}

// spec FTEF-18.37: a statement that indexes or selects from a value that takes neither is that
// value alone, which does nothing unless it calls or stores
#[test]
fn a_statement_that_stops_at_its_first_value() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nfloat x; float() g = {{ return 1; }}; struct S {{ float a; }}; \
             S s2;\nvoid() f = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let nothing = "Statement does not do anything";
    for (statement, found_at) in [
        ("x[1] = 2;", "["),
        ("x.y = 2;", "."),
        ("s2.a[1] = 2;", "["),
        ("3[1] = 2;", "["),
        ("x[1];", "["),
        ("x[1] + 1;", "["),
        ("x[1]++;", "["),
    ] {
        assert_eq!(
            found(statement),
            [nothing.to_owned(), format!("expected ;, found {found_at}")],
            "{statement}"
        );
    }
    for statement in ["g()[1] = 2;", "x = x[1];"] {
        assert_eq!(found(statement), ["expected ;, found ["], "{statement}");
    }
}

// spec FTEF-18.38: a definition's value ends before a `[` its value does not take, the
// definition is checked with it, then wants its `;` there
#[test]
fn a_definition_that_stops_at_a_stray_index() {
    let found = |source: &str| -> Vec<String> {
        diags(&format!(
            "float x; .float ff; entity e; const float c = 3;\n{source}\nvoid() main = {{}};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let semicolon = "Missing semicolon at end of definition";
    let not_a_type = "\"[\" is not a type";
    assert_eq!(
        found("float q = x[1];"),
        ["initializer for 'q' is not constant", semicolon, not_a_type]
    );
    assert_eq!(found(".float q = ff[1];"), [semicolon, not_a_type]);
    assert_eq!(found("float q = c[1];"), [semicolon, not_a_type]);
    assert_eq!(
        found("float q = e[1];"),
        ["Cannot cast from entity to float"]
    );
    assert_eq!(
        found("void() f = { local float q = x[1]; };"),
        [semicolon, "Statement does not do anything"]
    );
    assert_eq!(
        found("void() f = { local float q = e[1]; };"),
        ["Cannot cast from entity to float"]
    );
}
