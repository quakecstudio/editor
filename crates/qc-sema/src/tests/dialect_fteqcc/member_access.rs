// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-24 Member access as FTEQCC types it: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-24.

use qc_diag::Code;

use crate::tests::fixtures::classes::class_messages;
use crate::tests::fixtures::definitions::fte_messages;
use crate::tests::fixtures::dialect_full::{defs_named, targets};
use crate::tests::fixtures::dialect_resolution::all_codes;
use crate::tests::{d, diags, fte_index_of, one};

// spec FTEF-24.7: a function type prints its parameters' marks, names and defaults
// spec FTEF-24.14: a default prints as QCC_VarAtOffset prints a constant of its type
#[test]
fn function_types_print_their_parameters() {
    for (ty, shown) in [
        ("void(float x, string y)", "void(float x, string y)"),
        ("void(float x, ...)", "void(float x, ...)"),
        (
            "void(float x, optional float y = 2)",
            "void(float x, optional float y = 2f)",
        ),
        (
            "void(float x = 0.5, vector v = '1 2 3', string s = \"a\")",
            "void(float x = 0.5f, vector v = '1 2 3', string s = \"a\")",
        ),
        ("void(__inout float x)", "void(inout float x)"),
        ("void(int x = 3)", "void(__int32 x = 0x3i)"),
        ("void(__uint32 x = 5)", "void(__uint32 x = 0x5u)"),
        ("void(__uint32 x = 0)", "void(__uint32 x = 0u)"),
        (
            "void(__int64 x = -1)",
            "void(__int64 x = 0xffffffffffffffffill)",
        ),
        ("void(__uint64 x = 7)", "void(__uint64 x = 0x7ull)"),
        ("void(__double x = 2.5)", "void(__double x = 2.5d)"),
        ("void(vector x = [1, 2, 3])", "void(vector x = '1 2 3')"),
        ("void(int x = 0x10)", "void(__int32 x = 0x10i)"),
    ] {
        assert_eq!(
            diags(&format!(
                "{ty} h = {{}}; float b; void() g = {{ b = h; }};\n"
            )),
            [(Code::E0213, format!("Cannot cast from {shown} to float"))],
            "{ty}"
        );
    }
}

// spec FTEF-24.13: a typedef of a class is the class, and its unknown members name the class
#[test]
fn a_typedef_of_a_class_is_the_class() {
    let unknown = |member: &str, class: &str| {
        one(
            Code::E0319,
            &format!("Unknown field \"{member}\" in class \"{class}\""),
        )
    };
    assert_eq!(
        class_messages(
            "#pragma target fte\nclass C4 { float f; };\ntypedef C4 T4;\nT4 t;\nvoid() g = { t.f = 1; \
             t.zz = 2; };\n"
        ),
        unknown("zz", "C4")
    );
    assert_eq!(
        class_messages(
            "#pragma target fte\ntypedef class C2 { float f; } T;\nT t;\nvoid() g = { t.f = 1; \
             t.q = 1; };\n"
        ),
        unknown("q", "C2")
    );
}

// spec FTEF-24.7: a default prints as `QCC_VarAtOffset` prints its constant: a float `%gf`, an
// integer `%#xi` of its 32 bits (`0i` for zero), a vector `'%g %g %g'`, a name as written
#[test]
fn defaults_print_as_their_constants() {
    let printed = |param: &str| -> String {
        let found = fte_messages(&format!(
            "const float k = 1;\nvoid(float a, optional {param}) g;\n\
             void(float a, optional {param}, float c) g;\n"
        ));
        let message = &found[0].1;
        let (_, rest) = message.split_once(" = ").unwrap();
        let (text, _) = rest.split_once(", float c").unwrap();
        text.to_owned()
    };
    for (param, text) in [
        ("float b = 0.5", "0.5f"),
        ("float b = - 2", "-2f"),
        ("float b = 1234567", "1.23457e+06f"),
        ("float b = 0.00001", "1e-05f"),
        ("float b = 1000000", "1e+06f"),
        ("float b = 100000", "100000f"),
        ("float b = 0.0001", "0.0001f"),
        ("float b = 3.0", "3f"),
        ("float b = k", "k"),
        ("vector b = '1 -2 0.00001'", "'1 -2 1e-05'"),
        ("int b = 3", "0x3i"),
        ("int b = -4", "0xfffffffci"),
        ("int b = - 4", "0xfffffffci"),
        ("int b = 0", "0i"),
    ] {
        assert_eq!(printed(param), text, "{param}");
    }
}

// spec FTEF-24.1: the selector is looked up as a value, so a local of its name hides the field:
// `target.target` with a parameter `entity target` is "target is not a field" (the pinned
// FTEQCC, 2026-10-27)
#[test]
fn a_local_hides_a_field_of_its_name_after_a_dot() {
    let index =
        fte_index_of(".string target;\nvoid(entity target) use = { target.target = \"\"; };\n");
    assert_eq!(all_codes(&index), [Code::E0318]);
}

// spec FTEF-24.6: an entity's member no definition has is "Unknown field" (the pinned FTEQCC,
// 2026-10-27)
#[test]
fn a_member_selector_reports_an_unknown_name() {
    let index = fte_index_of("entity e;\nvoid() f = { e.nofield = 1; };\n");
    let errors: Vec<&str> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    assert_eq!(errors, ["Unknown field \"nofield\" in class \"entity\""]);
}

const MEMBER_ACCESS_DEFS: &str = ".float health; .vector origin; float g; entity self;\n";

fn body(statements: &str) -> String {
    format!(
        "{MEMBER_ACCESS_DEFS}void() f = {{ local float a; local vector v; local string s; {statements} }};\n"
    )
}

// spec FTEF-24.1: an entity's field is the value it holds, its type the field's (each case of
// this file agrees with the pinned FTEQCC, 2026-10-27)
#[test]
fn an_entitys_field_is_its_value() {
    assert_eq!(
        diags(&body("a = self.health + 1; v = self.origin * 2;")),
        []
    );
    assert_eq!(
        diags(&body("a = self.origin * \"s\";")),
        [
            (
                Code::E0302,
                "type mismatch for * (vector and string)".to_owned()
            ),
            (
                Code::W0232,
                "Implicit conversion from vector to float".to_owned()
            ),
            (Code::E0213, "Cannot cast from vector to float".to_owned()),
        ]
    );
}

// spec FTEF-24.1: a member that names a definition that is no field is "NAME is not a field"
// spec QCD-4.24: E0318 "NAME is not a field"
#[test]
fn a_non_field_member_is_an_error() {
    assert_eq!(
        diags(&body("a = self.g;")),
        one(Code::E0318, "g is not a field")
    );
}

// spec FTEF-24.2: x, y and z (and r, g, b) are a vector's float components, on a `.vector`
// field `.float` fields; any other name is unsupported
// spec QCD-4.20: E0314 "unsupported vector swizzle '.NAME'"
#[test]
fn vector_components() {
    assert_eq!(diags(&body("a = v.x + v.y + v.z + v.r;")), []);
    assert_eq!(
        diags(&body("a = v.w;")),
        one(Code::E0314, "unsupported vector swizzle '.w'")
    );
    assert_eq!(
        diags(&body("a = v.q;")),
        one(Code::E0314, "unsupported vector swizzle '.q'")
    );
}

// spec FTEF-24.3: a constant string's length is an int; one that is no constant is "not a
// constant", and another name "unsupported string method"
// spec QCD-4.21: E0315 "unsupported string method NAME"
// spec QCD-4.22: E0316 "not a constant"
#[test]
fn string_length() {
    assert_eq!(diags(&body("a = \"abc\".length;")), []);
    assert_eq!(
        diags(&body("a = s.length;")),
        one(Code::E0316, "not a constant")
    );
    assert_eq!(
        diags(&body("a = \"abc\".size;")),
        one(Code::E0315, "unsupported string method size")
    );
}

// spec FTEF-24.4: a struct's member has the member's type
// spec FTEF-24.5: through a pointer to something other than a struct or union, indirection is
// an error
// spec QCD-4.23: E0317 "indirection in TYPE - not a struct or union"
#[test]
fn struct_members_and_pointers() {
    let source = "struct pt { float px; vector pv; };\n\
                  void() f = { local pt p; local float a; local float *q; \
                  a = p.px + 1; a = p.pv * \"s\"; };\n";
    assert_eq!(
        diags(source),
        [
            (
                Code::E0302,
                "type mismatch for * (vector and string)".to_owned()
            ),
            (
                Code::W0232,
                "Implicit conversion from vector to float".to_owned()
            ),
            (Code::E0213, "Cannot cast from vector to float".to_owned()),
        ]
    );
    assert_eq!(
        diags("void() f = { local float *q; local float a; a = q->x; };\n"),
        one(Code::E0317, "indirection in float - not a struct or union")
    );
}

// spec FTEF-24.6: a class's member is looked up in the base's class and its parents, whatever
// member of another class the name also is
#[test]
fn class_members_by_the_bases_class() {
    let source = "entity self;\nclass W;\nclass V { float Visible; };\n\
                  class W { nonvirtual float Visible(void); W m_next; virtual void Draw(void); };\n\
                  float W::Visible(void) { return 1; };\n\
                  void W::Draw(void) { W w = this; w = w.m_next; \
                  if (w && w.Visible() && w.m_next.Visible()) { } };\n";
    assert_eq!(diags(source), []);
}

// spec FTEF-24.20: a member selected from an object's field, an array's element or a value in
// parentheses is its own class's, not the first class's that has the name
#[test]
fn a_member_is_of_the_class_of_the_value_before_it() {
    let source = "entity self;\nclass A { float Count; nonvirtual void() Go; };\n\
                  class B { float Count; nonvirtual void() Go; };\n\
                  class C { B m_b; };\nvoid A::Go() {}\nvoid B::Go() {}\n\
                  float out;\nvoid(C c) f = { local B many[2]; c.m_b.Go(); (c.m_b).Go(); \
                  many[1].Go(); out = c.m_b.Count; };\n";
    let index = fte_index_of(source);
    let of_b = |name: &str| {
        let class = defs_named(&index, "B")[0];
        *defs_named(&index, name)
            .iter()
            .find(|def| index.defs[def.index()].member_of == Some(class))
            .unwrap()
    };
    let used = |name: &str, times: usize| {
        let all = targets(&index, source, name);
        all[all.len() - times..].to_vec()
    };
    assert_eq!(used("Go", 3), [of_b("Go"); 3]);
    assert_eq!(used("Count", 1), [of_b("Count")]);
}

// spec FTEF-24.8: an array's `length` is the array's, an int, whatever its elements are
#[test]
fn an_arrays_length() {
    let source = "string styles[] = { \"a\", \"b\" };\n\
                  void() f = { local float n; n = styles.length; n = n * 2; };\n";
    assert_eq!(diags(source), []);
}

// spec FTEF-24.15: a member of a class declared but never defined
// spec QCD-4.72: E0371 "Class \"CLASS\" is not defined, cannot access member \"NAME\""
// spec FTEF-30.10: a conditional of more than three words is "oversized ternary result"
// spec QCD-4.71: E0370 "oversized ternary result"
#[test]
fn undefined_classes_and_oversized_conditionals() {
    let messages = |source: &str| -> Vec<(Code, String)> {
        fte_index_of(source)
            .diagnostics
            .iter()
            .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
            .collect()
    };
    assert_eq!(
        messages("class C; C c; float x;\nvoid() g = { x = c.y; };\n"),
        [(
            Code::E0371,
            "Class \"C\" is not defined, cannot access member \"y\"".to_owned()
        )]
    );
    assert_eq!(
        messages("class C : entity { float m; }; C c; float x;\nvoid() g = { x = c.y; };\n"),
        [(Code::E0319, "Unknown field \"y\" in class \"C\"".to_owned())]
    );
    assert_eq!(
        messages(
            "struct S { float a, b, c, d; }; S s1, s2; float c;\n\
             void() g = { local S r = c ? s1 : s2; };\n"
        ),
        [(Code::E0370, "oversized ternary result".to_owned())]
    );
}

// spec FTEF-24.1: `e.(expr)` selects the field the expression's value is, of the type it holds;
// a value that is no field is "NAME is not a field", NAME the value's (`QCC_GetSRefName`)
#[test]
fn fields_selected_by_an_expression() {
    let messages = |statement: &str| -> Vec<String> {
        fte_index_of(&format!(
            "#pragma target fte\n.float fa, fb; .string fs; var .float fv = fa; entity e; \
             float x; float c; float farr[3]; __variant va; class C : entity {{ float m; }}; \
             C cc;\nvoid() f = {{ {statement} }};\n"
        ))
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.message.clone())
        .collect()
    };
    for fine in [
        "x = e.(fa);",
        "x = e.(fv);",
        "e.(fv) = 1;",
        "x = e.(va);",
        "x = e.(c ? fa : fb);",
    ] {
        assert!(messages(fine).is_empty(), "{fine}: {:?}", messages(fine));
    }
    assert_eq!(
        messages("local string q = e.(fv);"),
        ["Cannot cast from float to string"]
    );
    assert_eq!(
        messages("x = e.(fs);"),
        ["Cannot cast from string to float"]
    );
    assert_eq!(messages("x = e.(x);"), ["x is not a field"]);
    assert_eq!(messages("x = e.(x + 1);"), ["float is not a field"]);
    assert_eq!(messages("x = e.(3);"), ["IMMEDIATE is not a field"]);
    assert_eq!(messages("x = e.(farr[1]);"), ["farr is not a field"]);
    assert_eq!(messages("x = cc.(x);"), ["x is not a field of class C"]);
}

// spec FTEF-24.10: a `.` after a value of a type with no members ends the expression: the
// statement goes on with the value, then the `.` is "expected ;, found ."
#[test]
fn a_dot_after_a_value_with_no_members() {
    let cases = [
        (
            "float a, b; void() g = { b = a.nope; };",
            vec![d(Code::E0204, "expected ;, found .")],
        ),
        (
            "float a, b; void() g = { b = a.x + 1; };",
            vec![d(Code::E0204, "expected ;, found .")],
        ),
        (
            "float a, b; void(float x) f = {}; void() g = { f(a.x); };",
            vec![d(Code::E0204, "expected ), found .")],
        ),
        (
            "float a, b; void() g = { b = (a.x); };",
            vec![d(Code::E0204, "expected ), found .")],
        ),
        (
            "float a, b; float c[2]; void() g = { b = c[a.x]; };",
            vec![d(Code::E0204, "expected ], found .")],
        ),
        // The construct's end is fatal at once, before what follows it is read.
        (
            "float a, b; string s; void(float x, float y) f = {}; void() g = { f((a.x), \"s\"); };",
            vec![d(Code::E0204, "expected ), found .")],
        ),
        (
            "float a, b; string s; void() g = { b = (a.x) + s; };",
            vec![d(Code::E0204, "expected ), found .")],
        ),
        (
            "float a, b; string s; float c[2]; void() g = { b = c[a.x] + s; };",
            vec![d(Code::E0204, "expected ], found .")],
        ),
        (
            ".float fl; float b; void() g = { b = fl.x; };",
            vec![d(Code::E0213, "Cannot cast from .float to float")],
        ),
        (
            "int i; float b; void() g = { b = i.x; };",
            vec![
                d(Code::E0125, "itof emulation: denormals are unsafe i"),
                d(Code::E0204, "expected ;, found ."),
            ],
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(diags(&format!("{source}\n")), expected, "{source}");
    }
}

// spec FTEF-24.11: a return names a type by its own name: a pointer `ptr`, a field `.T`, a
// function `__function`
// spec FTEF-34.1: "'NAME' returned TYPE, expected TYPE" and "'NAME' returned nothing, expected
// TYPE"
#[test]
fn a_return_names_types_by_their_own_names() {
    let defs = "#pragma target fte\nfloat *p; .float fa; void() h = {};\n";
    let returned = |what: &str| d(Code::W0257, &format!("'g' returned {what}, expected void"));
    assert_eq!(
        diags(&format!(
            "{defs}void() g = {{ return p; return fa; return h; return (float*)p; }};\n"
        )),
        [
            returned("ptr"),
            returned(".float"),
            returned("__function"),
            returned("ptr"),
        ]
    );
    let nothing = |ret: &str| {
        let message = format!("'g' returned nothing, expected {ret}");
        let found = diags(&format!(
            "{defs}{ret_type} g = {{ return; }};\n",
            ret_type = match ret {
                "ptr" => "float*()",
                _ => "void()()",
            }
        ));
        assert_eq!(found, [d(Code::W0256, &message)], "{ret}");
    };
    nothing("ptr");
    nothing("__function");
}
