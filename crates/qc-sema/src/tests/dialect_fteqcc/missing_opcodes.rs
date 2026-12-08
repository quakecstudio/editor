// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-27 Opcodes the target lacks: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-27.

use qc_diag::Code;

use crate::tests::fixtures::emulation::{
    ADD_I, DIV_I, MEMGETVAL, MUL_I, SUB_I, loadp, typed, unable,
};
use crate::tests::fixtures::pointers::{add, id, pointer_fte};
use crate::tests::fixtures::terms::term_body;
use crate::tests::recorded::{PreludeCase, Table, table};
use crate::tests::{d, diags, helper, not_valid};

fn emulation_body(statements: &str) -> String {
    format!(
        "void() g = {{ local float a; local int i; local string s; local entity e; {statements} \
         }};\n"
    )
}

// spec FTEF-27.2: an integer opcode with no helper is "NAME function not defined", then refused
// spec FTEF-27.5: refused, with the FTE target suggested when it has the opcode
// spec QCD-4.26: E0320 "Opcode ... not valid for target"
// spec QCD-7.77: W0235 for an emulation's notes
#[test]
fn integer_opcodes_need_a_helper() {
    assert_eq!(
        diags(&emulation_body("i = i + i;")),
        [
            d(
                Code::W0235,
                "AddInt function not defined: cannot emulate int+int"
            ),
            d(
                Code::E0320,
                "Opcode \"+|ADD_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
        ]
    );
    assert_eq!(
        diags(&emulation_body("i = i * i;")),
        [
            d(
                Code::W0235,
                "MulInt function not defined: cannot emulate int*int"
            ),
            d(
                Code::E0320,
                "Opcode \"*|MUL_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
        ]
    );
    let defined = "int(int a, int b) AddInt = { return a; };\n\
                   void() g = { local int i; i = i + i; };\n";
    assert_eq!(diags(defined), []);
}

// spec FTEF-27.27: an int converted to a float with no `itof` warns that denormals are unsafe,
// naming the value, which F313 makes an error
// spec QCD-7.79: W0237 for an emulation's denormal warnings
#[test]
fn conversions_warn_of_denormals() {
    assert_eq!(
        diags(&emulation_body("a = a + i;")),
        [d(Code::E0125, "itof emulation: denormals are unsafe i")]
    );
    assert_eq!(
        diags(&emulation_body("a = i < i;")),
        [
            d(Code::E0125, "itof emulation: denormals are unsafe i"),
            d(Code::E0125, "itof emulation: denormals are unsafe i"),
        ]
    );
}

// spec FTEF-27.3: a string offset warns, then converts the float and adds integers
// spec QCD-7.78: W0236 "OP_ADD_SF: string+float may be unsafe"
#[test]
fn string_offsets() {
    assert_eq!(
        diags(&emulation_body("s = s + a;")),
        [
            d(Code::W0236, "OP_ADD_SF: string+float may be unsafe"),
            d(Code::E0125, "ftoi emulation: denormals are unsafe"),
            d(
                Code::W0235,
                "AddInt function not defined: cannot emulate int+int"
            ),
            d(
                Code::E0320,
                "Opcode \"+|ADD_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
        ]
    );
}

// spec FTEF-27.3: an entity offset needs the nextent builtin, else ADD_EI is refused
#[test]
fn entity_offsets() {
    assert_eq!(
        diags(&emulation_body("e = e + 1;")),
        [
            d(Code::W0235, "the nextent builtin is not defined"),
            d(Code::E0320, "Opcode \"+|ADD_EI\" is not supported."),
        ]
    );
}

// spec FTEF-27.27: `%` with no `mod` function is expanded into opcodes the target has
#[test]
fn remainders_expand() {
    assert_eq!(diags(&emulation_body("a = a % a;")), []);
}

// spec FTEF-27.27: a float shift with no `pow`, `floor` or `bitshift` is refused, and an integer
// shift by a constant is a product
#[test]
fn shifts() {
    assert_eq!(
        diags(&emulation_body("a = a << a;")),
        [
            d(
                Code::W0235,
                "bitshift function not defined: cannot emulate OP_LSHIFT_F*"
            ),
            d(Code::E0320, "Opcode \"<<|LSHIFT_F\" is not supported."),
        ]
    );
    assert_eq!(
        diags(&emulation_body("i = i << 2i;")),
        [
            d(
                Code::W0235,
                "MulInt function not defined: cannot emulate int*int"
            ),
            d(
                Code::E0320,
                "Opcode \"*|MUL_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
        ]
    );
}

// spec FTEF-27.3: `<=>` of strings needs `strcmp`, else it is a fatal error
// spec QCD-4.27: E0321 "strcmp function not defined: cannot emulate string<=>string"
#[test]
fn string_comparison_needs_strcmp() {
    assert_eq!(
        diags(&emulation_body("a = s <=> s;")),
        [d(
            Code::E0321,
            "strcmp function not defined: cannot emulate string<=>string"
        )]
    );
}

// spec FTEF-27.1: an opcode the target has is emitted as it is
#[test]
fn the_fte_target_has_them() {
    let source = format!(
        "#pragma target fte\n{}",
        emulation_body("i = i + i; i = i * i; a = a + i;")
    );
    assert_eq!(diags(&source), []);
}

// spec FTEF-27.6: `&&` of an entity and a float is `OP_AND_F` on the standard target, with no
// diagnostic
#[test]
fn logic_of_other_types() {
    assert_eq!(diags(&emulation_body("a = (e && a);")), []);
}

// spec FTEF-27.8: a cast of an operand emits its conversion, which is emulated in turn: an
// unsigned value converted to a float is `OP_CONV_ITOF`, then the utof warning
// spec QCD-7.80: W0238 "utof emulation: will break if NAME is big"
#[test]
fn operand_conversions_are_emulated() {
    let source = "void() g = { local float a; local __uint32 u; a = (a + u); };\n";
    assert_eq!(
        diags(source),
        [
            d(Code::E0125, "itof emulation: denormals are unsafe u"),
            d(Code::W0238, "utof emulation: will break if u is big"),
        ]
    );
}

fn no_helper(name: &str, what: &str) -> (Code, String) {
    d(
        Code::W0235,
        &format!("{name} function not defined: cannot emulate {what}"),
    )
}

// spec FTEF-27.7: unsigned `<` and `>=` are float comparisons of converted operands, the `>=`
// swapped, when the target has no integer comparison
#[test]
fn unsigned_comparisons() {
    let converted = [
        d(Code::E0125, "itof emulation: denormals are unsafe u"),
        d(Code::W0238, "utof emulation: will break if u is big"),
        d(Code::E0125, "itof emulation: denormals are unsafe u"),
        d(Code::W0238, "utof emulation: will break if u is big"),
    ];
    assert_eq!(typed("if (u < u) a = 1;"), converted);
    assert_eq!(typed("if (u >= u) a = 1;"), converted);
}

// spec FTEF-27.7: unsigned division warns that it assumes the high bit clear, then divides as
// signed
#[test]
fn unsigned_division() {
    assert_eq!(
        typed("u = u / u;"),
        [
            d(
                Code::W0235,
                "OP_DIV_U emulation: assuming the high bit is not set..."
            ),
            no_helper("DivInt", "int/int"),
            not_valid("/|DIV_I"),
        ]
    );
}

// spec FTEF-27.7: `^` of vectors is `(a & ~b) | (b & ~a)`, whose opcodes are replaced or emitted
// spec FTEF-27.9: `&` and `|` of vectors and a float bit clear are emitted with no check
#[test]
fn replaced_opcodes_are_not_checked() {
    for quiet in [
        "v = v ^ v;",
        "v = v | v;",
        "v |= v;",
        "a = a &~ 1;",
        "a &~= 1;",
        "a = !i;",
        "if (p > q) a = 1;",
    ] {
        assert_eq!(typed(quiet), [], "{quiet}");
    }
}

// spec FTEF-27.10: a pointer offset is scaled by the pointee's size in words and added with
// `OP_ADD_PIW`, whose emulation multiplies by 4 and adds
#[test]
fn pointer_offsets() {
    assert_eq!(
        typed("p = p + 1;"),
        [no_helper("AddInt", "int+int"), not_valid("+|ADD_I")]
    );
    assert_eq!(
        typed("p = p + i;"),
        [
            no_helper("MulInt", "int*int"),
            not_valid("*|MUL_I"),
            no_helper("AddInt", "int+int"),
            not_valid("+|ADD_I"),
        ]
    );
}

// spec FTEF-27.10: a subtraction's size is the unsigned size negated, which is truncated
// spec QCD-7.76: W0234 for a constant truncated
#[test]
fn pointer_subtraction_truncates_its_size() {
    assert_eq!(
        typed("p = p - 1;"),
        [
            d(
                Code::W0234,
                "Constant int operand 4294967295 will be truncated to -1"
            ),
            no_helper("AddInt", "int+int"),
            not_valid("+|ADD_I"),
        ]
    );
}

// spec FTEF-27.10: two pointers of different types are "incompatible pointer types", a fatal
// error; of one type, their difference is divided by the size
// spec QCD-4.33: E0327 for incompatible pointer types
#[test]
fn pointer_differences() {
    assert_eq!(
        typed("i = p - r;"),
        [d(Code::E0327, "incompatible pointer types")]
    );
    assert_eq!(
        typed("i = p - q;"),
        [
            no_helper("SubInt", "int-int"),
            not_valid("-|SUB_I"),
            no_helper("DivInt", "int/int"),
            not_valid("/|DIV_I"),
        ]
    );
}

// spec FTEF-27.10: under `undefwordsize`, pointer arithmetic on `void` is an error
// spec QCD-4.32: E0326 for pointer arithmetic that assumes a size
#[test]
fn undefined_word_size() {
    let undefined = "#pragma flag enable undefwordsize\n";
    let source = format!("{undefined}void() g = {{ local void *w; local int i; w = w + i; }};\n");
    assert_eq!(
        diags(&source),
        [
            d(Code::E0326, "void* maths was disabled."),
            no_helper("AddInt", "int+int"),
            not_valid("+|ADD_I"),
        ]
    );
}

const ADD_INT: &str = "AddInt function not defined: cannot emulate int+int";

// spec FTEF-27.10: a struct pointed at is sized by its layout, a subtraction's size truncated
#[test]
fn struct_pointer_arithmetic_scales_by_the_layout() {
    let add = [d(Code::W0235, ADD_INT), d(Code::E0320, ADD_I)];
    assert_eq!(
        diags("struct S { float a; }; S *p; void() g = { p = p + 1; };\n"),
        add
    );
    assert_eq!(
        diags("struct S { float a; }; void() g = { local S *p = 0; p++; };\n"),
        add
    );
    assert_eq!(
        diags("struct S { float a; vector v; }; S *p; void() g = { p = p - 1; };\n"),
        [
            d(
                Code::W0234,
                "Constant int operand 4294967292 will be truncated to -4"
            ),
            d(Code::W0235, ADD_INT),
            d(Code::E0320, ADD_I),
        ]
    );
}

// spec FTEF-27.27: a constant shift is by `1 << n`, so a shift by 0 folds, and `>>` ends with the
// division as a plain statement
#[test]
fn constant_shifts_fold_by_their_power() {
    assert_eq!(diags(&emulation_body("i = i << 0;")), []);
    assert_eq!(
        diags(&emulation_body("i = i << 2;")),
        [helper("MulInt", "int*int"), d(Code::E0320, MUL_I)]
    );
    assert_eq!(
        diags(&emulation_body("i = i >> 0;")),
        [
            d(Code::E0125, "itof emulation: denormals are unsafe i"),
            helper("SubInt", "~int"),
            d(Code::E0320, SUB_I),
            helper("SubInt", "~int"),
            d(Code::E0320, SUB_I),
            d(Code::E0320, DIV_I),
        ]
    );
    let uint16 = |index: &str| {
        diags(&format!(
            "__uint16 *q; void() g = {{ local int i = q[{index}]; }};\n"
        ))
    };
    let tail = [
        d(
            Code::W0235,
            "OP_DIV_U emulation: assuming the high bit is not set...",
        ),
        helper("DivInt", "int/int"),
        d(Code::E0320, DIV_I),
    ];
    let mut one = vec![d(Code::W0235, MEMGETVAL), loadp("LOADP_I")];
    one.extend(tail.iter().cloned());
    assert_eq!(uint16("1"), one);
    let mut zero = vec![
        d(Code::W0235, MEMGETVAL),
        loadp("LOADP_I"),
        helper("MulInt", "int*int"),
        d(Code::E0320, MUL_I),
    ];
    zero.extend(tail.iter().cloned());
    assert_eq!(uint16("0"), zero);
}

// spec FTEF-27.2: a power's helper is named `pow` in the warning
#[test]
fn a_power_warns_of_pow() {
    let found = diags(&emulation_body("i = i >> i;"));
    assert_eq!(found.first(), Some(&helper("pow", "int*^int")));
}

// spec FTEF-27.11: 64-bit bitwise opcodes and field loads are plain statements, refused fatally
// and never reported at global scope; a vector's `&` and `|` are forced
// spec FTEF-34.11: a refused opcode is still emitted, at global scope reported as such
#[test]
fn plain_statements_and_refused_opcodes() {
    let refused = |name: &str, op: &str| {
        d(
            Code::E0320,
            &format!(
                "Opcode \"{name}|{op}\" not valid for target. Consider the use of: #pragma target fte"
            ),
        )
    };
    assert_eq!(
        diags("__double d, e; __double z; void() h = { z = d & e; };\n"),
        [
            refused("=", "CONV_DI64"),
            refused("=", "CONV_DI64"),
            refused("&", "BITAND_I")
        ]
    );
    assert_eq!(
        diags("__int64 a, b, c; void() h = { c = a | b; };\n"),
        [refused("|", "BITOR_I")]
    );
    assert_eq!(
        diags("vector v, w; vector x = v & w;\n"),
        [d(Code::E0214, "initializer for 'x' is not constant")]
    );
    assert_eq!(
        diags("entity e; .__int64 fl; __int64 l = e.fl;\n"),
        [d(Code::E0214, "initializer for 'l' is not constant")]
    );
    assert_eq!(
        diags("string s; string t = s + 1;\n"),
        [
            d(Code::W0236, "OP_ADD_SF: string+float may be unsafe"),
            helper("AddInt", "int+int"),
            d(Code::E0320, ADD_I),
            unable("ADD_I"),
            d(Code::E0214, "initializer for 't' is not constant"),
        ]
    );
}

// spec FTEF-27.12: an int comparison emulated as `OP_EQ_FNC` gives a float, stored with no
// conversion; an unsigned one is cast back, so a `__uint64`'s truth value needs `OP_CONV_U64F`
#[test]
fn an_emulated_comparison_has_the_type_of_its_opcode() {
    let int = "void() g = { local int i; local int j; local float b; b = (i == j); b = (i && j); \
               b = (i || j); };\n";
    assert_eq!(diags(int), []);
    let unsigned = "__uint64 ul; float b; void() g = { b = !ul; };\n";
    assert_eq!(diags(unsigned), [u64f()],);
}

// spec FTEF-27.13: a 64-bit `==` or `!=` compares each word, each with its comparison warnings
#[test]
fn a_64_bit_comparison_compares_each_word() {
    let constant = d(Code::W0239, "Result of comparison is constant");
    assert_eq!(
        diags("__int64 l; float b; void() g = { b = (l != l); };\n"),
        [constant.clone(), constant.clone()],
    );
    assert_eq!(
        diags("__int64 l; __int64 m; float b; void() g = { b = (l == m); b = !l; };\n"),
        [],
    );
    assert_eq!(
        diags("__uint64 ul; float b; void() g = { b = (ul == ul); };\n"),
        [constant.clone(), constant, u64f()],
    );
}

fn u64f() -> (Code, String) {
    d(
        Code::E0320,
        "Opcode \"=|CONV_U64F\" not valid for target. Consider the use of: #pragma target fte_6614",
    )
}

// spec FTEF-27.12: an unsigned operator emulated by its signed one stays unsigned, so a folded
// `1u << 0u` masks a `__uint64` with no conversion (FreeCS `XRInput.qc`)
#[test]
fn an_emulated_unsigned_operator_stays_unsigned() {
    let source = "#pragma target fte_5768\n__uint64 ul; float f; void() g = { if (ul & (1u << \
                  0u)) f = 1; f = ul & (2u - 1u) ? 1 : 0; };\n";
    assert_eq!(diags(source), []);
}

// spec FTEF-27.16: a statement's result is a temporary named by its offset, the first free one of
// its size, which the emulation warnings name
#[test]
fn temporaries_are_named_by_their_offset() {
    let itof = |statement: &str| -> Vec<String> {
        diags(&format!(
            "string s; float x, i, q; int ii; __int8 c8; vector v; __double d;\n\
             void() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .filter(|m| m.starts_with("itof emulation"))
        .collect()
    };
    let unsafe_ = |name: &str| format!("itof emulation: denormals are unsafe {name}");
    assert_eq!(itof("x = c8;"), [unsafe_("temp_0")]);
    assert_eq!(itof("s[i] += x;"), [unsafe_("temp_1")]);
    assert_eq!(itof("q = (__bfloat)d;"), [unsafe_("temp_0")]);
    assert_eq!(itof("x = ii;"), [unsafe_("ii")]);
    // A vector's temporary is three words, so the next one is at offset 3.
    assert_eq!(itof("v = (v + v) * c8;"), [unsafe_("temp_3")]);
}

// spec FTEF-27.27: a float shift is emulated with `pow` or `powf` and `floor`, or with
// `bitshift`; with only one of `pow` and `floor` it is refused
#[test]
fn a_shift_needs_pow_and_floor_or_bitshift() {
    let warned = |helpers: &str| {
        diags(&format!("{helpers}{}", emulation_body("a = a << a;")))
            .iter()
            .any(|(code, _)| *code == Code::W0235)
    };
    let pow = "float(float a, float b) pow = { return a; };\n";
    let floor = "float(float a) floor = { return a; };\n";
    let bitshift = "float(float a, float b) bitshift = { return a; };\n";
    assert!(warned(pow), "pow alone");
    assert!(warned(floor), "floor alone");
    assert!(!warned(&format!("{pow}{floor}")), "pow and floor");
    assert!(!warned(bitshift), "bitshift");
}

// spec FTEF-27.2: an opcode the target lacks is emulated
// spec FTEF-34.9: a statement at global scope cannot be generated
#[test]
fn emulations_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&EMULATIONS.rows());
}

/// Opcodes the standard target emulates, at global scope and in a body: the pinned FTEQCC's diagnostics for each.
const EMULATIONS: Table = table!("emulations.jsonl");

// spec FTEF-27.14: a pointer's prefix step is its pointee's size, `--` negated with the warning
#[test]
fn a_pointers_prefix_step_is_its_size() {
    let truncated = |unsigned: &str, negated: &str| {
        d(
            Code::W0234,
            &format!("Constant int operand {unsigned} will be truncated to {negated}"),
        )
    };
    let defs = "vector *pv; void *pw;";
    assert_eq!(pointer_fte(&format!("{defs} ++pv; ++p; ++pw;")), []);
    assert_eq!(pointer_fte("--p;"), [truncated("4294967295", "-1")]);
    assert_eq!(
        pointer_fte(&format!("{defs} --pv;")),
        [truncated("4294967293", "-3")]
    );
    assert_eq!(
        pointer_fte(&format!("{defs} --pw;")),
        [truncated("4294967295", "-1")]
    );
    assert_eq!(id("++p;"), add());
    let [helper, refusal] = add();
    assert_eq!(id("--p;"), [truncated("4294967295", "-1"), helper, refusal]);
}

// spec FTEF-27.2: `~` of an integer with no `SubInt` refuses `OP_SUB_I`, the opcode it became
#[test]
fn bitwise_not_of_an_integer() {
    assert_eq!(
        term_body("a = ~i;")[..2],
        [
            d(
                Code::W0235,
                "SubInt function not defined: cannot emulate ~int"
            ),
            d(
                Code::E0320,
                "Opcode \"-|SUB_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
        ]
    );
}
