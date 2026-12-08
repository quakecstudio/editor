// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-22 The flags and the target the casts read: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-22.

use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::fixtures::casts::codes;
use crate::tests::fixtures::statements::lined;
use crate::tests::{FILE, codes_with, diags, one};

// spec FTEF-22.6: a value is cast with the flags at the token after it
#[test]
fn flags_at_the_token_after_the_value() {
    assert_eq!(
        codes("float x =\n#pragma flag enable lax\n\"a\";\n"),
        [Code::W0229]
    );
    assert_eq!(
        codes("float x = \"a\"\n#pragma flag enable lax\n;\n"),
        [Code::W0229]
    );
    assert_eq!(
        codes("#pragma flag enable lax\n#pragma flag disable lax\nfloat y = \"a\";\n"),
        [Code::E0213]
    );
}

// spec FTEF-22.2: under `qccx` a float casts to an entity or a string and back, with
// "Implicit cast"; a double to an entity and a string to a vector stay refused
#[test]
fn qccx_casts_floats_entities_and_strings() {
    let qccx = "#pragma flag enable qccx\n";
    assert_eq!(
        diags(&format!("{qccx}float x = \"a\";\n")),
        one(Code::W0220, "Implicit cast from string to float")
    );
    assert_eq!(
        diags(&format!("{qccx}entity e = 1;\n")),
        one(Code::W0220, "Implicit cast from float to entity")
    );
    assert_eq!(codes(&format!("{qccx}entity e = 1.5;\n")), [Code::W0220]);
    assert_eq!(
        diags(&format!("{qccx}string s = 1;\n")),
        one(Code::W0220, "Implicit cast from float to string")
    );
    assert_eq!(
        diags(&format!("{qccx}entity e = 1i;\n")),
        one(Code::W0220, "Implicit cast from __int32 to entity")
    );
    assert_eq!(codes(&format!("{qccx}entity e = 1d;\n")), [Code::E0213]);
    assert_eq!(codes(&format!("{qccx}vector v = \"a\";\n")), [Code::E0213]);
    assert_eq!(
        codes(&format!("{qccx}void() g = {{ entity e; float x = e; }};\n")),
        [Code::W0220]
    );
    assert_eq!(
        codes("void() g = { entity e; float x = e; };\n"),
        [Code::E0213]
    );
    // `-Fqccx` and `-std=qccx` ignore F314, the pragma does not.
    assert_eq!(codes_with("float x = \"a\";\n", &["-Fqccx"]), []);
    assert_eq!(codes_with("float x = \"a\";\n", &["-std=qccx"]), []);
}

// spec FTEF-22.4: `QCC_SetDefaultProperties` clears `flag_undefwordsize` before the second
// autoprototyping pass, so a target a later pragma sets holds only after it there
#[test]
fn the_second_pass_starts_on_the_standard_target() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let source = "float *p = \"a\";\n#pragma target dp\nfloat *q = \"a\";\n";
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        autoproto: Some(true),
        ..ModuleInput::default()
    });
    let codes: Vec<Code> = analysis.diagnostics().map(|d| d.diagnostic.code).collect();
    assert_eq!(codes, [Code::W0220, Code::E0237]);
}

// spec FTEF-22.3: a cycle's two frames are converted before "state type mismatch", given once,
// and a fatal conversion ends the header; a named enum value converts by its typedef's type
#[test]
fn state_headers_and_typedef_enum_values() {
    let lax = "#pragma flag enable lax\n";
    assert_eq!(
        codes(&format!("{lax}void() g = [++ \"a\" .. \"b\"] {{}};\n")),
        [Code::W0230, Code::W0230, Code::E0238]
    );
    assert_eq!(codes("void() g = [++ \"a\" .. \"b\"] {};\n"), [Code::E0227]);
    // A frame that is no literal is converted by the check stage, under `lax` with the warning.
    assert_eq!(
        codes(&format!("{lax}string s; void() g = [++ s .. 2] {{}};\n")),
        [Code::W0230, Code::E0238]
    );
    assert_eq!(
        codes("void() g = [++ nope .. 2] {};\n"),
        [Code::E0301, Code::E0238]
    );
    // A missing last frame is the parser's error alone, as the pinned FTEQCC gives it.
    assert_eq!(codes("void() g = [++ 1 .. ] {};\n"), [Code::E0201]);
    assert_eq!(
        codes("#pragma flag enable typeexplicit\nvoid() g = [1i, 5] {};\n"),
        [Code::E0236]
    );
    assert_eq!(
        codes("typedef string str;\nconst str s = \"a\";\nenum { A = s };\n"),
        [Code::E0227]
    );
}

// spec FTEF-22.8: pointers cast by their pointees and functions by `typecmp_lax`
#[test]
fn pointers_and_functions_cast_by_typecmp_lax() {
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nstruct S {{ float a; }};\nvoid() g = {{ local float *pf; local S *ps; \
             local float **ppf; local void(float) f2; local void(float, ...) f4; local void(int) f3; \
             {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert_eq!(
        messages("pf = ps;"),
        ["Implicit cast from struct S* to float*"]
    );
    assert_eq!(
        messages("ps = ppf;"),
        ["Implicit cast from float** to struct S*"]
    );
    assert!(messages("f2 = f4; f4 = f2;").is_empty());
    assert_eq!(
        messages("f2 = f3;"),
        ["Implicit cast from void(__int32) to void(float)"]
    );
}

// spec FTEF-22.9: a truth value is its own type, to which a float case does not convert, the
// mismatch reported at the token after the switch's body, where the cases are converted; a
// switch of a sum takes it
#[test]
fn a_switch_of_a_truth_value_takes_no_float_case() {
    let logical = "float a, b;\nvoid() f = {\nswitch (a || b)\n{\ncase 0:\nbreak;\n}\nf();\n};\n";
    assert_eq!(
        lined(logical),
        [(
            8,
            "Implicit type mismatch. Needed bool, got float.".to_owned()
        )]
    );
    let compared =
        "float a, b;\nvoid() f = {\nswitch (a < b) { case 1: break; default: break; }\n};\n";
    assert_eq!(
        lined(compared),
        [(
            4,
            "Implicit type mismatch. Needed bool, got float.".to_owned()
        )]
    );
    let sum = "float a, b;\nvoid() f = {\nswitch (a + b)\n{\ncase 0:\nbreak;\n}\n};\n";
    assert_eq!(lined(sum), []);
}
