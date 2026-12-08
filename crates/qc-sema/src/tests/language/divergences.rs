// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-27 Divergences from id's qcc: the tests that pin `docs/spec/language.md`, section QC-27.

use crate::symbol::FileId;
use crate::tests::fte_index_of;

// spec QC-27.16: the FTEQCC forms nested past the limit that the parser stops, an aggregate,
// an initialiser list, a `?:` in its middle and an `=` chain, each 100000 deep, resolve through
// the semantic model with every diagnostic inside the file
#[test]
fn reviewer_deep_fteqcc_trees_resolve() {
    let n = 100_000;
    let in_body = |body: String| format!("float a;\nvoid() f = {{\n{body}\n}};\n");
    for source in [
        format!("{}float x;{};\n", "struct { ".repeat(n), "} s;".repeat(n)),
        format!("float x[1] = {}1{};\n", "{".repeat(n), "}".repeat(n)),
        in_body(format!("a = {}1{};", "a ? ".repeat(n), " : 1".repeat(n))),
        in_body(format!("{}1;", "a = ".repeat(n))),
    ] {
        let index = fte_index_of(&source);
        for d in &index.diagnostics {
            assert_eq!(d.file, FileId::new(0));
            assert!(d.diagnostic.span.end <= source.len(), "{d:?}");
        }
    }
}
