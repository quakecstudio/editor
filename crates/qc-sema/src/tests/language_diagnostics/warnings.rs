// SPDX-License-Identifier: GPL-3.0-or-later

//! QCD-7 Warnings: the tests that pin `docs/spec/language-diagnostics.md`, section QCD-7.

use qc_diag::Code;

use crate::tests::fixtures::casts::codes;
use crate::tests::{codes_with, diags, one};

// spec QCD-7.70: W0229 "Implicit lax cast from TYPE to TYPE" for a cast `lax` lets through
// spec FTEF-22.1: under `lax` a cast FTEQCC refuses is the warning "Implicit lax cast", in an
// initialiser, a default value, a local's initialiser and a strict enum's value
#[test]
fn lax_makes_refused_casts_warnings() {
    let lax = "#pragma flag enable lax\n";
    assert_eq!(
        diags(&format!("{lax}float x = \"a\";\n")),
        one(Code::W0229, "Implicit lax cast from string to float")
    );
    assert_eq!(
        diags(&format!("{lax}void() g = 5;\n")),
        one(Code::W0229, "Implicit lax cast from float to void()")
    );
    assert_eq!(
        diags(&format!("{lax}.float fl = 1;\n")),
        one(Code::W0229, "Implicit lax cast from float to .float")
    );
    assert_eq!(codes(&format!("{lax}string s = '1 2 3';\n")), [Code::W0229]);
    assert_eq!(
        codes(&format!("{lax}void() g = {{ float x = \"a\"; }};\n")),
        [Code::W0229]
    );
    assert_eq!(
        codes(&format!("{lax}float(float a = \"a\") g = #2;\n")),
        [Code::W0229]
    );
    assert_eq!(codes("float(float a = \"a\") g = #2;\n"), [Code::E0213]);
    assert_eq!(
        diags(&format!(
            "{lax}enum class E : float {{ A }};\nfloat x = E::A;\n"
        )),
        one(Code::W0229, "Implicit lax cast from enum E:float to float")
    );
    assert_eq!(
        codes("enum class E : float { A };\nfloat x = E::A;\n"),
        [Code::E0213]
    );
    // The flag holds from where the pragma sets it to where one clears it.
    assert_eq!(
        codes(&format!(
            "{lax}float x = \"a\";\n#pragma flag disable lax\nfloat y = \"a\";\n"
        )),
        [Code::W0229, Code::E0213]
    );
    assert_eq!(codes_with("float x = \"a\";\n", &["-Flax"]), [Code::W0229]);
    // `-Werror` makes the warning an error.
    assert_eq!(
        codes_with(&format!("{lax}float x = \"a\";\n"), &["-Werror"]),
        [Code::E0125]
    );
    // A pragma in an `extern "C"` block that names no saved flag holds after it.
    assert_eq!(
        codes("extern \"C\" {\n#pragma flag enable lax\n}\nfloat x = \"a\";\n"),
        [Code::W0229]
    );
}

// spec QCD-7.71: W0230 "Implicit type mismatch." under `lax`
// spec QCD-3.38: E0238 "state type mismatch" for a cycle's frame `lax` let through
// spec FTEF-22.3: a value nothing converts is "Implicit type mismatch", a warning under `lax`
// that keeps the value, the enum's name then counted as with no value, and a cycle's frame
// then "state type mismatch"; the kinds are named by `basictypenames`
#[test]
fn lax_conversions_and_mismatches() {
    let lax = "#pragma flag enable lax\n";
    let mismatch = "Implicit type mismatch. Needed float, got string.";
    assert_eq!(diags("enum { A = \"a\" };\n"), one(Code::E0227, mismatch));
    assert_eq!(
        diags(&format!("{lax}enum {{ A = \"a\" }};\n")),
        one(Code::W0230, mismatch)
    );
    assert_eq!(
        codes(&format!(
            "{lax}enum {{ A = \"a\", B }};\nfloat x = B;\nfloat x = 2;\n"
        )),
        [Code::W0230, Code::E0363]
    );
    assert_eq!(
        codes(&format!(
            "{lax}enum {{ A = \"a\", B }};\nfloat x = B;\nfloat x = 1;\n"
        )),
        [Code::W0230]
    );
    assert_eq!(
        diags("#pragma flag enable assumeint\nenum { A = \"a\" };\n"),
        one(
            Code::E0227,
            "Implicit type mismatch. Needed integer, got string."
        )
    );
    assert_eq!(
        diags("void() g = [\"a\", g] {};\n"),
        one(Code::E0227, mismatch)
    );
    assert_eq!(
        codes(&format!("{lax}void() g = [\"a\", g] {{}};\n")),
        [Code::W0230]
    );
    assert_eq!(
        diags(&format!("{lax}void() g = [++ \"a\" .. 2] {{}};\n")),
        vec![
            (Code::W0230, mismatch.to_owned()),
            (Code::E0238, "state type mismatch".to_owned())
        ]
    );
    // A name converts by its definition's type, before its constness is read.
    assert_eq!(
        codes("const string s = \"a\";\nenum { A = s };\n"),
        [Code::E0227]
    );
    assert_eq!(
        codes(&format!(
            "{lax}const string s = \"a\";\nenum {{ A = s, B }};\nfloat x = B;\nfloat x = 1;\n"
        )),
        [Code::W0230]
    );
    assert_eq!(codes("float c;\nenum { A = c };\n"), [Code::E0228]);
}
