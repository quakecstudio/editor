// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's fixed names (PRJ-5.19) and DOS's rules for its files (PRJ-7.4), as the
//! preprocessor reads them.

use std::ffi::OsString;
use std::path::Path;

use qc_lexer::Dialect;

use super::{codes, tokens};
use crate::{CommandLine, FileOutput, FileRules, Loader, MemoryLoader, Preprocessor, stored_among};

/// `a.qc` holding `text` preprocessed under `dialect` with the module's `defines` and `fixed`
/// names.
fn fixed(dialect: Dialect, defines: &[&str], names: &[&str], text: &str) -> FileOutput {
    let mut loader = MemoryLoader::new();
    loader.insert("a.qc", text.as_bytes());
    let defines: Vec<(String, String)> = defines
        .iter()
        .map(|d| match d.split_once('=') {
            Some((name, value)) => (name.to_owned(), value.to_owned()),
            None => ((*d).to_owned(), String::new()),
        })
        .collect();
    let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    let mut pp = Preprocessor::new(loader)
        .with_dialect(dialect)
        .with_defines(&defines)
        .with_fixed(&names);
    pp.preprocess_file(Path::new("a.qc")).unwrap()
}

const REDEFINE: &str = "#define N 2\nN\n#undef N\nN\n";

// spec PRJ-5.19: under the vanilla dialect a #define or #undef of a fixed name changes nothing
// and is no redefinition; a name not fixed follows the file
#[test]
fn a_fixed_name_keeps_its_value_under_vanilla() {
    let out = fixed(Dialect::Vanilla, &["N=1"], &["N"], REDEFINE);
    assert_eq!(tokens(&out), "1 1");
    assert!(codes(&out).is_empty(), "{:?}", codes(&out));
    let out = fixed(Dialect::Vanilla, &["N=1"], &[], REDEFINE);
    assert_eq!(tokens(&out), "2 N");
    let out = fixed(Dialect::Vanilla, &[], &["N"], REDEFINE);
    assert_eq!(tokens(&out), "N N");
    assert!(codes(&out).is_empty(), "{:?}", codes(&out));
}

// spec PRJ-5.19: under FTEQCC a #define, #append or #undef of a fixed name changes nothing,
// with no warning, defined or not; #ifdef reads the module's value
#[test]
fn a_fixed_name_keeps_its_value_under_fteqcc() {
    let text = "#define N 2\n#append N 3\nN\n#undef N\n#ifdef N\nyes\n#else\nno\n#endif\n";
    let out = fixed(Dialect::Fteqcc, &["N=1"], &["N"], text);
    assert_eq!(tokens(&out), "1 yes");
    assert!(codes(&out).is_empty(), "{:?}", codes(&out));
    let out = fixed(Dialect::Fteqcc, &[], &["N"], text);
    assert_eq!(tokens(&out), "N no");
    assert!(codes(&out).is_empty(), "{:?}", codes(&out));
    let out = fixed(Dialect::Fteqcc, &["N=1"], &[], text);
    assert_eq!(tokens(&out), "2 3 no");
}

// spec PRJ-5.19: a fixed name is matched as the table searches when it is used: in any case
// once caseinsens is on, exactly otherwise
#[test]
fn a_fixed_name_is_matched_as_the_table_searches() {
    let text = "#define n 2\nN n\n#undef N\nN\n";
    let out = fixed(Dialect::Fteqcc, &["N=1"], &["N"], text);
    assert_eq!(tokens(&out), "1 2 1");
    let mut loader = MemoryLoader::new();
    loader.insert("a.qc", text.as_bytes());
    let mut pp = Preprocessor::new(loader)
        .with_dialect(Dialect::Fteqcc)
        .with_fixed(&["N".to_owned()])
        .with_command_line(CommandLine::new(&["-Fcaseinsens"]))
        .with_defines(&[("N".to_owned(), "1".to_owned())]);
    let out = pp.preprocess_file(Path::new("a.qc")).unwrap();
    assert_eq!(tokens(&out), "1 1 1");
}

/// A preprocessor of `files` on a file system that matches case, under `rules` and `dialect`.
fn dos(files: &[(&str, &[u8])], rules: FileRules, dialect: Dialect) -> Preprocessor<MemoryLoader> {
    let mut loader = MemoryLoader::new();
    for (path, text) in files {
        loader.insert(*path, text.to_vec());
    }
    Preprocessor::new(loader)
        .with_dialect(dialect)
        .with_file_rules(rules)
}

// spec PRJ-7.4: under DOS's rules a file, and each component of its path, opens in another
// case than its directory stores, and its path is the stored spelling
#[test]
fn dos_rules_open_a_name_in_any_case() {
    let files: [(&str, &[u8]); 2] = [("SUB/Defs.qc", b"float x;"), ("a.qc", b"")];
    let mut loader = MemoryLoader::new();
    for (path, text) in files {
        loader.insert(path, text);
    }
    let (path, text) = FileRules::Dos
        .open(&mut loader, Path::new("sub/defs.QC"))
        .unwrap();
    assert_eq!(path, Path::new("SUB/Defs.qc"));
    assert_eq!(text, b"float x;");
    assert!(
        FileRules::Host
            .open(&mut loader, Path::new("sub/defs.QC"))
            .is_err()
    );
    assert!(
        FileRules::Dos
            .open(&mut loader, Path::new("sub/gone.qc"))
            .is_err()
    );
    let (path, _) = FileRules::Host
        .open(&mut loader, Path::new("SUB/Defs.qc"))
        .unwrap();
    assert_eq!(path, Path::new("SUB/Defs.qc"));
    assert_eq!(loader.stored_name(Path::new("sub")), Some("SUB".into()));
}

// spec PRJ-7.4: under DOS's rules a file's text ends before its first Ctrl-Z; the host's rules
// read every byte
#[test]
fn dos_rules_end_a_file_at_its_first_ctrl_z() {
    let mut loader = MemoryLoader::new();
    loader.insert("a.qc", b"one\x1atwo\x1athree".to_vec());
    loader.insert("b.qc", b"\x1a".to_vec());
    let (_, text) = FileRules::Dos.open(&mut loader, Path::new("a.qc")).unwrap();
    assert_eq!(text, b"one");
    let (_, text) = FileRules::Dos.open(&mut loader, Path::new("b.qc")).unwrap();
    assert_eq!(text, b"");
    let (_, text) = FileRules::Host
        .open(&mut loader, Path::new("a.qc"))
        .unwrap();
    assert_eq!(text, b"one\x1atwo\x1athree");
}

// spec PRJ-7.4: the preprocessor opens the root and each #include by DOS's rules, under the
// vanilla dialect and FTEQCC's
#[test]
fn the_preprocessor_opens_files_by_dos_rules() {
    for dialect in [Dialect::Vanilla, Dialect::Fteqcc] {
        let files: [(&str, &[u8]); 2] = [
            ("A.QC", b"#include \"b.qh\"\nmain\x1a after"),
            ("B.qh", b"inc\x1a gone"),
        ];
        let mut pp = dos(&files, FileRules::Dos, dialect);
        let out = pp.preprocess_file(Path::new("a.qc")).unwrap();
        assert_eq!(tokens(&out), "inc main", "{dialect:?}");
        assert!(codes(&out).is_empty(), "{dialect:?}: {:?}", codes(&out));
        let mut pp = dos(&files, FileRules::Host, dialect);
        assert!(
            pp.preprocess_file(Path::new("a.qc")).is_err(),
            "{dialect:?}"
        );
    }
}

// spec PRJ-7.4: of the files a loader holds by path, the entry a name finds in its directory
// is the spelling stored there, under that directory and at that depth only
#[test]
fn stored_among_gives_the_spelling_held_in_the_directory() {
    let held = [
        Path::new("Top.qc"),
        Path::new("SUB/Defs.qc"),
        Path::new("SUB/deep/X.qc"),
        Path::new("other/Y.qc"),
    ];
    let found = |path: &str| stored_among(Path::new(path), held);
    assert_eq!(found("top.QC"), Some(OsString::from("Top.qc")));
    assert_eq!(found("SUB/defs.qc"), Some(OsString::from("Defs.qc")));
    assert_eq!(found("SUB/DEEP"), Some(OsString::from("deep")));
    assert_eq!(
        found("sub/Defs.qc"),
        None,
        "the parent is matched as written"
    );
    assert_eq!(found("SUB/y.qc"), None, "a name in another directory");
    assert_eq!(found("SUB/deep/gone.qc"), None);
}
