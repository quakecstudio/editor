// SPDX-License-Identifier: GPL-3.0-or-later

//! QCD-3 Declaration and type errors: the tests that pin `docs/spec/language-diagnostics.md`, section QCD-3.

use qc_diag::Code;

use crate::tests::fixtures::casts::codes;
use crate::tests::fixtures::resolution::resolved_codes;
use crate::tests::{codes_with, diags, one};

// spec QCD-3.36: E0236 "Automatic type conversions disabled." under `typeexplicit`
// spec FTEF-22.3: `typeexplicit` refuses any conversion of an enum's value or a state frame,
// and reads no initialiser's cast
#[test]
fn typeexplicit_refuses_conversions() {
    let explicit = "#pragma flag enable typeexplicit\n";
    let message = |got: &str| {
        one(
            Code::E0236,
            &format!("Automatic type conversions disabled. Needed float, got {got}."),
        )
    };
    assert_eq!(
        diags(&format!("{explicit}enum {{ A = 1i }};\n")),
        message("integer")
    );
    assert_eq!(
        diags(&format!("{explicit}enum {{ A = 0i }};\n")),
        message("integer")
    );
    assert_eq!(
        diags(&format!("{explicit}enum {{ A = '1 2 3' }};\n")),
        message("vector")
    );
    assert_eq!(codes(&format!("{explicit}enum {{ A = 1 }};\n")), []);
    assert_eq!(
        diags(&format!(
            "{explicit}#pragma flag enable assumeint\nenum {{ A = 1.5 }};\n"
        )),
        one(
            Code::E0236,
            "Automatic type conversions disabled. Needed integer, got float."
        )
    );
    assert_eq!(codes(&format!("{explicit}float x = 1i;\n")), []);
    assert_eq!(
        diags(&format!("{explicit}void() g = [1i, g] {{}};\n")),
        message("integer")
    );
    assert_eq!(codes("void() g = [1i, g] {};\n"), []);
    assert_eq!(
        codes(&format!(
            "{explicit}const float c = 1;\nenum {{ A = c }};\n"
        )),
        []
    );
    assert_eq!(
        codes_with("enum { A = 1i };\n", &["-Ftypeexplicit"]),
        [Code::E0236]
    );
}

// spec QCD-3.37: E0237 "pointer<->string casts were disabled." at the value
// spec FTEF-22.4: the DarkPlaces target, `undefwordsize` and `-std=gmqcc` make a string cast
// to a pointer "pointer<->string casts were disabled.", `void*` and `char*` too, and a pointer
// to a string not; the target and the options set it in order
#[test]
fn undefined_word_size() {
    let disabled = one(Code::E0237, "pointer<->string casts were disabled.");
    assert_eq!(diags("#pragma target dp\nfloat *p = \"a\";\n"), disabled);
    assert_eq!(diags("#pragma target dp\nvoid *p = \"a\";\n"), disabled);
    assert_eq!(diags("#pragma target dp\n__uint8 *p = \"a\";\n"), disabled);
    assert_eq!(
        diags("#pragma flag enable undefwordsize\nfloat *p = \"a\";\n"),
        disabled
    );
    assert_eq!(
        codes("#pragma target darkplaces\nvoid() g = { float *p; string s = p; };\n"),
        [Code::W0220]
    );
    for source in [
        "#pragma target dp\n#pragma target fte\nfloat *p = \"a\";\n",
        "#pragma target dp\n#pragma flag disable undefwordsize\nfloat *p = \"a\";\n",
        "#pragma target bogus\nfloat *p = \"a\";\n",
    ] {
        assert_eq!(
            codes(source)
                .into_iter()
                .filter(|c| *c != Code::W0117)
                .collect::<Vec<_>>(),
            [Code::W0220],
            "{source}"
        );
    }
    for (args, code) in [
        (&["-Tdp"][..], Code::E0237),
        (&["-Tdp_1"][..], Code::E0237),
        (&["-Fundefwordsize"][..], Code::E0237),
        (&["-std=gmqcc"][..], Code::E0237),
        (&["-Fundefwordsize", "-Tid"][..], Code::W0220),
        (&["-Tdp", "-Tfte"][..], Code::W0220),
        (&["-Tdp", "-Tparse"][..], Code::E0237),
    ] {
        assert_eq!(codes_with("float *p = \"a\";\n", args), [code], "{args:?}");
    }
}

// spec QCD-3.39: E0239 "extern is not supported with this target format" at the definition
// spec FTEF-22.5: an `extern` function is an error unless the target at the end is one of FTE's
#[test]
fn extern_needs_an_fte_target() {
    let refused = one(
        Code::E0239,
        "extern is not supported with this target format",
    );
    assert_eq!(diags("extern void(float x) h;\n"), refused);
    assert_eq!(
        diags("#pragma target fte\nextern void(float x) h;\n#pragma target id\n"),
        refused
    );
    assert_eq!(
        diags("#pragma target dp\nextern void(float x) h;\n"),
        refused
    );
    for source in [
        "#pragma target fte\nextern void(float x) h;\n",
        "extern void(float x) h;\n#pragma target fte\n",
        "#pragma target ftedebug\nextern void(float x) h;\n",
        "#pragma target fteh2\nextern void(float x) h;\n",
    ] {
        assert_eq!(codes(source), [], "{source}");
    }
    assert_eq!(codes_with("extern void(float x) h;\n", &["-Tfte"]), []);
    assert_eq!(
        codes_with("#pragma target id\nextern void(float x) h;\n", &["-Tfte"]),
        [Code::E0239]
    );
}

// spec QCD-3.5, QC-11.5: redeclaring a name with another type is a type mismatch.
#[test]
fn redeclaration_with_other_type_is_e0205() {
    assert_eq!(resolved_codes("float a;\nvector a;"), [Code::E0205]);
}

// spec QCD-3.6, QC-11.5: initialising a definition twice is "NAME redeclared".
#[test]
fn second_initialiser_is_e0206() {
    assert_eq!(resolved_codes("float a = 1;\nfloat a = 2;"), [Code::E0206]);
}

// spec QCD-3.11, QC-11.8: a global function never defined is reported after all files.
#[test]
fn undefined_function_is_e0211() {
    assert_eq!(resolved_codes("void() f;"), [Code::E0211]);
}
