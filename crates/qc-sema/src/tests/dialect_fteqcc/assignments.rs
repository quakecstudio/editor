// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-29 Assignments: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-29.

use qc_diag::Code;

use crate::tests::fixtures::dialect_full::defs_named;
use crate::tests::fixtures::emulation::{ADD_I, BITAND_I, BITOR_I, SUB_I};
use crate::tests::fixtures::pointers::pointer_fte;
use crate::tests::recorded::{PreludeCase, SourceCase, Table, table};
use crate::tests::{d, diags, fte_index_of, helper};

fn body(statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "const float k = 3;\n.float fl; .vector fv;\nentity self;\n\
         void() g = {{ local float a; local vector v; local string s; local entity e; \
         local float arr[4]; {statement} }};\n"
    ))
}

fn of(cases: &[(Code, &str)]) -> Vec<(Code, String)> {
    cases.iter().map(|&(c, m)| (c, m.to_owned())).collect()
}

// spec FTEF-29.1: an assignment to a read-only reference warns "Assignment to const"
// spec FTEF-29.3: and the store warns "Assignment to constant NAME"
// spec QCD-7.83: W0241 for an assignment to a constant
#[test]
fn assignment_to_a_constant() {
    assert_eq!(
        body("k = 1;"),
        of(&[
            (Code::W0241, "Assignment to const"),
            (Code::W0241, "Assignment to constant k"),
        ])
    );
}

// spec FTEF-29.25: a prefix step's value is the variable it stored to, which is not read-only, so
// an assignment to it warns nothing
#[test]
fn assignment_to_a_prefix_step() {
    assert_eq!(body("++a = 3;"), []);
    assert_eq!(body("--a = 3;"), []);
}

// spec FTEF-29.3: an assignment's result is read-only and carries the value stored
#[test]
fn assignment_to_an_assignment() {
    assert_eq!(
        body("(a = 2) = 3;"),
        of(&[
            (Code::W0241, "Assignment to const"),
            (Code::W0241, "Assignment to constant IMMEDIATE"),
        ])
    );
}

// spec FTEF-29.15: a call's value is an alias of the return, which may be assigned to, plainly,
// in a chain and with a compound operator
#[test]
fn assignment_to_a_call_is_silent() {
    let source = concat!(
        "entity self; .vector origin; void end_sys_fields;\n",
        "float() gf = { return 1; };\nvector() gv = { return self.origin; };\n",
        "void() f = { gf() = 2; gf() += 2; self.origin = gv() = [1, 2, 3]; };\n",
    );
    assert_eq!(diags(source), []);
}

// spec FTEF-29.15: a return larger than a vector is read back into a temporary, which is
// read-only
#[test]
fn assignment_to_a_large_return_warns() {
    let source = concat!(
        "#pragma target fte_6614\nentity self; void end_sys_fields;\n",
        "struct big { float a, b, c, d; };\n",
        "struct small { float a, b; };\n",
        "big() gb = { local big r; r.a = 1; return r; };\n",
        "small() gs = { local small r; r.a = 1; return r; };\n",
        "void() f = { local big v; local small w; v.a = 2; w.a = 2; gb() = v; gs() = w; };\n",
    );
    let found: Vec<_> = diags(source)
        .into_iter()
        .filter(|(code, _)| *code == Code::W0241)
        .collect();
    assert_eq!(
        found,
        of(&[
            (Code::W0241, "Assignment to const"),
            (Code::W0241, "Assignment to constant big"),
        ])
    );
}

// spec FTEF-29.2: `=` casts the value to the target's type, and a refused cast is fatal
#[test]
fn a_plain_store_casts() {
    assert_eq!(
        body("a = s;"),
        of(&[(Code::E0213, "Cannot cast from string to float")])
    );
}

// spec FTEF-29.2: a compound assignment with no opcode for the operands casts the value
#[test]
fn a_compound_store_casts() {
    assert_eq!(
        body("a += s;"),
        of(&[(Code::E0213, "Cannot cast from string to float")])
    );
}

// spec FTEF-29.4: a compound result of a type the left side cannot hold is a fatal error
// spec QCD-4.30: E0324 for an implicit type mismatch on assignment
#[test]
fn an_implicit_mismatch() {
    assert_eq!(
        body("a *= v;"),
        of(&[(
            Code::E0324,
            "Implicit type mismatch on assignment to a. Needed float, got vector."
        )])
    );
}

// spec FTEF-29.2: compound assignments with an opcode for their operands are quiet
#[test]
fn quiet_compound_stores() {
    for case in [
        "v *= v;",
        "v *= a;",
        "self.fl = 1;",
        "e.fv *= 2;",
        "a -= 1;",
        "a |= 4;",
    ] {
        assert_eq!(body(case), [], "{case}");
    }
}

// spec FTEF-29.3: an array named bare is a pointer to its elements, not an l-value
#[test]
fn an_array_head() {
    assert_eq!(
        body("arr = 1;"),
        of(&[(Code::E0213, "Cannot cast from float to float*")])
    );
}

// spec FTEF-29.6: an assignment that is a condition of if, while, do or for warns unless it is
// parenthesised
// spec QCD-7.84: W0242 for an assignment used as a truth value
#[test]
fn assignment_as_a_condition() {
    let suggest = of(&[(
        Code::W0242,
        "suggest parenthesis for assignment used as truth value",
    )]);
    for case in [
        "if (a = 1) a = 2;",
        "while (a = 1) a = 2;",
        "do a = 2; while (a = 1);",
        "for (; a = 1;) a = 2;",
        "for (a = 0; a = 1; a = 2) a = 3;",
        "if (a = 1 && a) a = 2;",
    ] {
        assert_eq!(body(case), suggest, "{case}");
    }
    for quiet in [
        "if ((a = 1)) a = 2;",
        "a = (a = 1) ? 2 : 3;",
        "if (!(a = 1)) a = 2;",
        "for (a = 1; ; a = 2) a = 3;",
    ] {
        assert_eq!(body(quiet), [], "{quiet}");
    }
}

// spec FTEF-29.1: an assignment to a post-increment's result is fatal
// spec QCD-4.28: E0322 for an assignment to a post-increment's result
#[test]
fn assignment_to_a_postincrement() {
    assert_eq!(
        body("a++ = 3;"),
        of(&[(Code::E0322, "Assignment to post-inc result")])
    );
}

// spec FTEF-29.5: a postfix update of a read-only operand is fatal
#[test]
fn postfix_of_a_constant() {
    assert_eq!(
        body("k++;"),
        of(&[(Code::E0322, "postincrement: lhs is readonly")])
    );
    assert_eq!(
        body("k--;"),
        of(&[(Code::E0322, "postdecrement: lhs is readonly")])
    );
    assert_eq!(body("a++; a--; self.fl++;"), []);
}

// spec FTEF-29.2: a compound assignment with no opcode for its types, even after the cast, is
// a fatal error
// spec QCD-4.29: E0323 for a type mismatch on assignment
#[test]
fn an_unsupported_compound() {
    assert_eq!(
        body("s += s;"),
        of(&[(
            Code::E0323,
            "Type mismatch on assignment. string += string is not supported"
        )])
    );
}

fn lax(statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "#pragma flag enable lax\n.float fl; entity self;\n\
         void() g = {{ local float a; local vector v; local string s; {statement} }};\n"
    ))
}

// spec FTEF-29.4: under `lax` an implicit mismatch is a warning, and the value stored keeps its
// type, which the store warns of, naming a field `base.field`
// spec FTEF-29.7: the store of a value of another type warns "type mismatch"
// spec QCD-7.85: W0243 for an implicit mismatch under lax
// spec QCD-7.114: W0240 for the store's type mismatch
#[test]
fn a_lax_mismatch_is_stored() {
    assert_eq!(
        lax("a *= v;"),
        of(&[
            (
                Code::W0243,
                "Implicit type mismatch on assignment to a. Needed float, got vector."
            ),
            (Code::W0240, "type mismatch: vector vector to float a"),
        ])
    );
    assert_eq!(
        lax("self.fl *= v;"),
        of(&[
            (
                Code::W0243,
                "Implicit type mismatch on assignment to self.fl. Needed float, got vector."
            ),
            (Code::W0240, "type mismatch: vector vector to float self.fl"),
        ])
    );
    // A lax cast gives the value the target's type, so a plain store has no mismatch.
    assert_eq!(
        lax("a = s;"),
        of(&[(Code::W0229, "Implicit lax cast from string to float")])
    );
}

// spec FTEF-29.3: a pointer or null stored to an array named bare is not an l-value
// spec QCD-4.31: E0325 for a left operand that is no l-value
#[test]
fn an_array_is_no_l_value() {
    for case in ["arr = p;", "arr = 0;"] {
        let source = format!("void() g = {{ local float arr[4]; local float *p; {case} }};\n");
        assert_eq!(
            diags(&source),
            of(&[(
                Code::E0325,
                "left operand must be an l-value (did you mean arr[0]?)"
            )]),
            "{case}"
        );
    }
}

// spec FTEF-29.1: a function's or a field's definition is constant, so read-only, whether or
// not its value is known; a `var` one is not
#[test]
fn functions_and_fields_are_read_only() {
    let source = |statement: &str| {
        format!(
            ".float fld; .vector fv; void() vf = {{ }}; var void() var_f;\n\
             void() g = {{ {statement} }};\n"
        )
    };
    assert_eq!(
        diags(&source("vf = vf;")),
        of(&[
            (Code::W0241, "Assignment to const"),
            (Code::W0241, "Assignment to constant vf"),
        ])
    );
    assert_eq!(
        diags(&source("fld = fv;")),
        of(&[
            (Code::W0241, "Assignment to const"),
            (Code::E0213, "Cannot cast from .vector to .float"),
        ])
    );
    assert_eq!(diags(&source("var_f = vf;")), []);
}

// spec FTEF-29.3: an assignment's result is read-only and carries the value stored, named
// spec FTEF-29.5: a postfix's result is a temporary that messages name by its type
#[test]
fn an_assignments_value_is_read_only() {
    let assigned = |inner: &str| diags(&format!("float a, b; void() g = {{ ({inner}) = 2; }};\n"));
    let constant = |name: &str| {
        of(&[
            (Code::W0241, "Assignment to const"),
            (Code::W0241, &format!("Assignment to constant {name}")),
        ])
    };
    assert_eq!(assigned("a = b"), constant("b"));
    assert_eq!(assigned("a = b++"), constant("float"));
    assert_eq!(
        assigned("a++"),
        of(&[(Code::E0322, "Assignment to post-inc result")])
    );
}

fn assignment_fte(statement: &str) -> Vec<(Code, String)> {
    fte_with("", statement)
}

fn fte_lax(statement: &str) -> Vec<(Code, String)> {
    fte_with("#pragma flag enable lax\n", statement)
}

fn fte_with(pragmas: &str, statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "#pragma target fte\n{pragmas}.float f; .int fi; .vector fv; entity e;\n\
         float *p; int *q; void *v; float arr[3]; string s; vector w; __variant x; int i;\n\
         void() fn = {{}}; void() g = {{ {statement} }};\n"
    ))
}

fn unsupported(left: &str, op: &str, right: &str) -> (Code, String) {
    (
        Code::E0323,
        format!("Type mismatch on assignment. {left} {op} {right} is not supported"),
    )
}

// spec FTEF-29.2: a compound assignment's types are named by their own names, the right side's
// the left side's when the cast changed it
// spec FTEF-24.11: a declared pointer is `ptr`, an array's address `T*`, a function
// `__function`, a field `.T`
#[test]
fn a_compound_mismatch_names_the_types_own_names() {
    let lax_cast = |from: &str, to: &str| {
        (
            Code::W0229,
            format!("Implicit lax cast from {from} to {to}"),
        )
    };
    let cast = |from: &str, to: &str| (Code::W0220, format!("Implicit cast from {from} to {to}"));
    assert_eq!(
        fte_lax("p *= w;"),
        [
            lax_cast("vector", "float*"),
            unsupported("ptr", "*=", "ptr")
        ]
    );
    assert_eq!(fte_lax("v += s;"), [unsupported("ptr", "+=", "ptr")]);
    assert_eq!(
        fte_lax("q += p;"),
        [cast("float*", "__int32*"), unsupported("ptr", "+=", "ptr")]
    );
    assert_eq!(fte_lax("arr += p;"), [unsupported("float*", "+=", "ptr")]);
    assert_eq!(
        fte_lax("arr += \"a\";"),
        [
            cast("string", "float*"),
            unsupported("float*", "+=", "float*")
        ]
    );
    assert_eq!(
        fte_lax("x += s;"),
        [unsupported("__variant", "+=", "__variant")]
    );
    let assignment_to_const = (Code::W0241, "Assignment to const".to_owned());
    assert_eq!(
        fte_lax("fn += fn;"),
        [
            assignment_to_const.clone(),
            unsupported("__function", "+=", "__function")
        ]
    );
    assert_eq!(
        fte_lax("f += f;"),
        [assignment_to_const, unsupported(".float", "+=", ".float")]
    );
}

// spec FTEF-29.2: an array named bare is its address in a compound assignment, which the store
// then refuses as no l-value
// spec FTEF-29.3: "left operand must be an l-value"
#[test]
fn a_compound_assignment_to_an_array_adds_to_its_address() {
    assert_eq!(
        assignment_fte("arr += 1;"),
        of(&[
            (
                Code::E0325,
                "left operand must be an l-value (did you mean arr[0]?)"
            ),
            (Code::W0319, "INTERNAL: over-freed refcount to arr"),
        ])
    );
}

// spec FTEF-29.2: a field updated in place by an opcode of its types is checked no further; with
// none for the value's type it is read, cast and stored
#[test]
fn a_field_is_updated_in_place_by_its_types_opcode() {
    for statement in [
        "e.f += 1;",
        "e.fi += 1.0;",
        "e.f += i;",
        "e.fv *= i;",
        "e.f |= i;",
    ] {
        assert_eq!(assignment_fte(statement), [], "{statement}");
    }
    assert_eq!(
        assignment_fte("e.f += \"a\";"),
        of(&[(Code::E0213, "Cannot cast from string to float")])
    );
    assert_eq!(
        assignment_fte("e.fv += 1.0;"),
        of(&[(Code::W0220, "Implicit cast from float to vector")])
    );
    // The standard target has no in-place opcode, so the field is read and added.
    assert_eq!(
        diags(".int fi; entity e; int i; void() g = { e.fi += i; };\n"),
        of(&[
            (
                Code::W0235,
                "AddInt function not defined: cannot emulate int+int"
            ),
            (
                Code::E0320,
                "Opcode \"+|ADD_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
        ])
    );
}

// spec FTEF-29.8: a compound assignment's and an extra argument's names are `QCC_GetRefName`'s,
// the store's `QCC_StoreSRefToRef`'s
#[test]
fn targets_are_named_as_getrefname_names_them() {
    let lax = |statement: &str| {
        diags(&format!(
            "#pragma target fte\n#pragma flag enable lax\n.float f; entity e; float *p; \
             float arr[3]; vector w;\naccessor A : float {{ get float y = {{ return 1; }}; }}; \
             A acc; void(float a) h = {{}};\nvoid() g = {{ {statement} }};\n"
        ))
    };
    let mismatch = |name: &str| {
        (
            Code::W0243,
            format!("Implicit type mismatch on assignment to {name}. Needed float, got vector."),
        )
    };
    assert_eq!(
        lax("arr[1] *= w;"),
        [
            mismatch("arr[IMMEDIATE]"),
            (
                Code::W0240,
                "type mismatch: vector vector to float arr".to_owned()
            ),
        ]
    );
    let ignored = |name: &str| {
        (
            Code::W0252,
            format!("too many parameters on call to h, argument {name} will be ignored"),
        )
    };
    for (call, name) in [
        ("h(1, arr[1]);", "arr[IMMEDIATE]"),
        ("h(1, e.f);", "e.f"),
        ("h(1, *p);", "p->TEMP"),
        ("h(1, acc.y);", "acc"),
    ] {
        let found: Vec<_> = lax(call)
            .into_iter()
            .filter(|(c, _)| *c == Code::W0252)
            .collect();
        assert_eq!(found, [ignored(name)], "{call}");
    }
}

// spec FTEF-29.9: a null constant casts as a null whatever its definition's type
#[test]
fn a_null_constant_of_any_type_casts_as_null() {
    let found = diags(
        "#pragma target fte\ntypedef float myf; const myf z = 0; const int zi = 0; string s; \
         entity e;\nvoid() g = { s = z; s = zi; e = zi; };\n",
    );
    assert_eq!(found, []);
}

// spec FTEF-29.7: a `void*` or `variant*` stored into a pointer, or from one, a `variant` either
// way, and a pointer whose type `typecmp_lax` takes, store with no "type mismatch"
#[test]
fn untyped_pointers_and_variants_store_silently() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nstruct S {{ float a; }}; struct T {{ float a; }}; \
             class A : entity {{ float m; }}; class B : A {{ float n; }};\n\
             float *pf; void *pv; __variant *pvar; void **ppv; S *ps; T *pt; A *pa; B *pb; \
             float **ppf; int **ppi; float q; __variant vv; entity e1;\n\
             void() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    for quiet in [
        "pf = pv;",
        "pf = pvar;",
        "pv = pf;",
        "pvar = pf;",
        "ps = pt;",
        "pa = pb;",
        "pb = pa;",
        "q = vv;",
        "vv = q;",
        "vv = e1;",
        "e1 = vv;",
    ] {
        assert!(found(quiet).is_empty(), "{quiet}");
    }
    assert_eq!(
        found("ppf = ppi;"),
        ["Implicit cast from __int32** to float**"]
    );
    assert_eq!(found("pf = ppv;"), ["Implicit cast from void** to float*"]);
}

// spec FTEF-29.12: a compound assignment or increment of an array named bare frees its head a
// second time
#[test]
fn an_array_head_updated_is_freed_twice() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nfloat *pf; float farr[3]; float q;\n\
             void() g = {{ local float la[2]; {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let lvalue = |name: &str| format!("left operand must be an l-value (did you mean {name}[0]?)");
    let freed = |name: &str| format!("INTERNAL: over-freed refcount to {name}");
    for statement in ["farr += 1;", "farr++;", "++farr;", "farr--;"] {
        assert_eq!(
            found(statement),
            [lvalue("farr"), freed("farr")],
            "{statement}"
        );
    }
    assert_eq!(found("la++;"), [lvalue("la"), freed("la")]);
    assert_eq!(found("farr = pf;"), [lvalue("farr")]);
}

// spec FTEF-29.11: a global initialised with a constant whose word is 0 takes it as a null
#[test]
fn a_named_null_initialises_any_global() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    for source in [
        "enum { H }; string s = H;",
        "const float z = 0; string s2 = z;",
        "const int zi = 0; string s3 = zi;",
    ] {
        assert_eq!(messages(source), Vec::<String>::new(), "{source}");
    }
    assert_eq!(
        messages("enum { H, K }; string s = K;"),
        ["Cannot cast from float to string"]
    );
    assert_eq!(
        messages("struct S { float a; }; const float z = 0; S st = z;"),
        ["Cannot cast from float to struct S"]
    );
    assert_eq!(
        messages("enum class E5 : float { M }; string s = E5::M;"),
        ["Cannot cast from enum E5:float to string"]
    );
}

// spec FTEF-29.24: a store through a pointer of a narrow integer, a 64-bit value or a struct is
// recorded whole in the tree, as a float's compound one is
#[test]
fn every_store_through_a_pointer_is_recorded_whole() {
    let index = fte_index_of(
        "#pragma target fte_5768\n__int8 *pc;\nfloat *pf;\n__int64 *pl; __int64 l;\n\
         typedef struct { float a; float b; } two_t; two_t *pt; two_t t2; int i;\n\
         void m() = { *pc = 1; };\nvoid f() = { *pf += 1; };\n\
         void w() = { pl[i] = l; };\nvoid s() = { *pt = t2; };\n",
    );
    let body = |name: &str| index.body(defs_named(&index, name)[0]).unwrap();
    for name in ["m", "f", "w", "s"] {
        assert_eq!(body(name).omitted(), None, "{name}");
    }
}

// spec FTEF-29.2: each compound assignment is its operator's opcode, emulated as the operator's
// spec FTEF-27.27: `^` of integers is `(a & ~b) | (b & ~a)`
#[test]
fn compound_assignments_emulate_their_operator() {
    for (op, first) in [
        ("-=", helper("SubInt", "int-int")),
        ("/=", helper("DivInt", "int/int")),
        ("|=", helper("BitorInt", "int|int")),
        ("&=", helper("BitandInt", "int&int")),
        ("&~=", helper("BitandInt", "int&int")),
        ("^=", helper("SubInt", "~int")),
        ("<<=", helper("pow", "int*^int")),
        (">>=", helper("pow", "int*^int")),
    ] {
        let found = diags(&format!("int i, j; void() g = {{ i {op} j; }};\n"));
        assert_eq!(found.first(), Some(&first), "{op}");
    }
    let not = [helper("SubInt", "~int"), d(Code::E0320, SUB_I)];
    let and = [helper("BitandInt", "int&int"), d(Code::E0320, BITAND_I)];
    let or = [helper("BitorInt", "int|int"), d(Code::E0320, BITOR_I)];
    let xor: Vec<(Code, String)> = [&not[..], &and[..], &not[..], &and[..], &or[..]].concat();
    assert_eq!(diags("int i, j; void() g = { i ^= j; };\n"), xor);
    assert_eq!(
        diags("int i, j; void() g = { i >>= j; };\n").len(),
        diags("int i, j; void() g = { i = i >> j; };\n").len()
    );
}

fn postfix(target: &str, statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "{target}\nfloat f, x; int i; string s; vector w; entity en; __double d; __uint u; \
         __int64 l; float *p; void *v; __int16 *c; struct st {{ int a : 3; int b : 5; }}; st b; \
         st *pb; __int8 c8;\nvoid() g = {{ {statement} }};\n"
    ))
}

// spec FTEF-29.5: a postfix adds 1 or -1 by its type's opcode, `--` too: `OP_ADD_I` of an int
// for an integer, a string and a pointer to a narrow type, `OP_ADD_U` for a uint, `OP_ADD_I64`,
// `OP_ADD_D`, and a pointer to words by `OP_ADD_PIW`
#[test]
fn a_postfix_adds_by_its_types_opcode() {
    let add = [helper("AddInt", "int+int"), d(Code::E0320, ADD_I)];
    for statement in ["i++;", "i--;", "u++;", "p--;", "v++;", "c--;", "x = i--;"] {
        let found = postfix("", statement);
        assert_eq!(found.get(..2), Some(&add[..]), "{statement}");
    }
    assert_eq!(postfix("", "f++; f--;"), []);
    let refused = |op: &str| {
        d(
            Code::E0320,
            &format!(
                "Opcode \"+|{op}\" not valid for target. Consider the use of: #pragma target fte"
            ),
        )
    };
    assert_eq!(postfix("", "l++;"), [refused("ADD_I64")]);
    assert_eq!(postfix("", "x = d--;").first(), Some(&refused("ADD_D")));
    assert_eq!(postfix("#pragma target fte", "p--; u++; l--; d++;"), []);
}

// spec FTEF-29.5: a string stepped by an integer warns of the store, a vector or an entity is
// "post increment operator not supported with this type"
// spec QCD-4.28: E0322 for a postfix of a type it does not step
#[test]
fn a_postfix_of_another_type_is_refused() {
    let fte = |statement: &str| postfix("#pragma target fte", statement);
    assert_eq!(
        fte("s++;"),
        [d(Code::W0240, "type mismatch: __int32 __int32 to string s")]
    );
    let unsupported = d(
        Code::E0322,
        "post increment operator not supported with this type",
    );
    for statement in ["w++;", "en--;", "x = w++;", "x = en++;"] {
        assert_eq!(
            fte(statement),
            std::slice::from_ref(&unsupported),
            "{statement}"
        );
    }
}

// spec FTEF-29.5: a bitfield not at its word's start is "post increment operator on bitfield";
// one at it, and an 8- or 16-bit integer, steps only when its value is discarded
// spec FTEF-2.12: an 8- or 16-bit integer is `ev_bitfld`
#[test]
fn a_postfix_of_a_bitfield() {
    let fte = |statement: &str| postfix("#pragma target fte", statement);
    let on_bitfield = d(Code::E0322, "post increment operator on bitfield");
    assert_eq!(fte("b.b++;"), std::slice::from_ref(&on_bitfield));
    assert_eq!(fte("x = b.b++;"), [on_bitfield]);
    let unsupported = d(
        Code::E0322,
        "post increment operator not supported with this type",
    );
    assert_eq!(fte("b.a++;"), []);
    assert_eq!(fte("c8--;"), []);
    assert_eq!(fte("for (c8++; x; b.a--) {}"), []);
    assert_eq!(fte("x = b.a--;"), std::slice::from_ref(&unsupported));
    assert_eq!(fte("x = c8++;"), [unsupported]);
    assert_eq!(
        fte("pb->a++;"),
        [d(Code::E0353, "ptr-to-bitfld has unsupported bit depth")]
    );
}

// spec FTEF-29.5: under `undefwordsize` a narrow pointer's step whose value is used is "not
// allowed to make assumptions about pointer sizes. sorry."; a discarded one steps
// spec QCD-4.32: E0326 for pointer arithmetic under `undefwordsize`
#[test]
fn a_narrow_pointers_step_under_undefwordsize() {
    let flag = "#pragma flag enable undefwordsize";
    let sorry = d(
        Code::E0322,
        "not allowed to make assumptions about pointer sizes. sorry.",
    );
    assert_eq!(postfix(flag, "x = c--;"), std::slice::from_ref(&sorry));
    assert_eq!(postfix(flag, "x = p[c++];"), [sorry]);
    let add = [helper("AddInt", "int+int"), d(Code::E0320, ADD_I)];
    for statement in ["c--;", "(c--);", "x = (c++, 1);", "x = 1, c++;"] {
        assert_eq!(postfix(flag, statement), add, "{statement}");
    }
    let blocked = d(
        Code::E0326,
        "Making assumptions about pointer sizes was blocked.",
    );
    assert_eq!(postfix(flag, "v++;").first(), Some(&blocked));
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&ASSIGNMENTS.rows()[0..250]);
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&ASSIGNMENTS.rows()[250..500]);
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_3_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&ASSIGNMENTS.rows()[500..750]);
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_4_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&ASSIGNMENTS.rows()[750..]);
}

/// Stores and comparisons between pointers, fields, functions, classes, entities, structs and
/// unions: the pinned FTEQCC's diagnostics for each.
const ASSIGNMENTS: Table = table!("assignments.jsonl");

// spec FTEF-29.25: a packed prefix step's value is not read-only, so an assignment to it warns
// nothing
#[test]
fn assignment_to_a_packed_prefix_step() {
    assert_eq!(pointer_fte("++sarr[1].b = 1;"), []);
}

/// The cases of [`global_arms_and_stores_are_statements`], each with the pinned FTEQCC's messages.
const GLOBAL_ARMS_AND_STORES_ARE_STATEMENTS_CASES: Table = table!("global_arms_and_stores.jsonl");

// spec FTEF-29.13: a store and a postfix copy are statements, an arm's store folded only into the
// statement whose temporary it stores (FTEF-30.3, FTEF-30.13)
#[test]
fn global_arms_and_stores_are_statements() {
    for case in GLOBAL_ARMS_AND_STORES_ARE_STATEMENTS_CASES.rows::<SourceCase>() {
        case.check(str::to_owned);
    }
}
