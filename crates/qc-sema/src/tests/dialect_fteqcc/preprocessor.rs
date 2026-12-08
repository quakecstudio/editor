// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-14 Preprocessor directives and macros: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-14.

use std::path::{Path, PathBuf};

use qc_diag::Code;
use qc_project::{MemoryLoader, build_graph, normalize};
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::expansion::{analysis_codes, expansion_module};
use crate::tests::fixtures::keywords::keyword_errors;
use crate::tests::fixtures::reviewer::{bound, fte_binding};

// spec FTEF-14.13: through `Db::analyze_module` under FTEQCC a macro's name followed by `!`
// stays a name, "Unknown value", in the source, in a body and after an argument; followed by
// `=`, white space or the end of an expansion it expands
#[test]
fn a_macro_followed_by_a_byte_that_does_not_end_its_word_is_unknown() {
    let errors = |define: &str, use_: &str| {
        let text = format!("#define N 5\n{define}\nvoid() g = {{ local float x; x = {use_}; }};\n");
        let files = [("a.qc", text.as_str())];
        let (mut db, input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
        analysis_codes(&db.analyze_module(&input))
    };
    for (define, use_) in [
        ("", "N!=5"),
        ("#define M N!=5", "M"),
        ("#define A(a) a!=5", "A(N)"),
        ("", "N\\\n"),
    ] {
        assert_eq!(errors(define, use_), [Code::E0301], "{define} {use_}");
    }
    for (define, use_) in [
        ("", "N==5"),
        ("", "N !=5"),
        ("#define M N !=5", "M"),
        ("#define A(a) a !=5", "A(N)"),
        ("#define M N", "M !=5"),
    ] {
        assert_eq!(errors(define, use_), [], "{define} {use_}");
    }
}

// spec FTEF-14.14: a name `##` makes is rendered as its own text, so it defines and resolves
// like any other.
#[test]
fn a_pasted_name_resolves() {
    let files = [(
        "a.qc",
        "#define NET(x) float x; float x ##_net;\nNET(health)\nvoid() f = { health_net = 1; };\n",
    )];
    let (mut db, input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert!(names.contains(&"health_net"), "{names:?}");
}

// spec FTEF-14.72: `-std=` sets every flag to its default and then a dialect's, in order with the
// `-K` options, and `-T` the target
#[test]
fn std_and_target_options() {
    let for_name = "float for;\nvoid() g = { for = 1; };\n";
    assert_eq!(keyword_errors(for_name, &["-std=qcc"]), []);
    assert_ne!(keyword_errors(for_name, &["-std=Qcc"]), []);
    assert_ne!(keyword_errors("long l;\n", &["-Klong", "-std=qcc"]), []);
    assert_eq!(
        keyword_errors("void() g = { for (;;) {} };\n", &["-std=qcc", "-Kfor"]),
        []
    );
    assert_eq!(
        keyword_errors("void() g = { loop { break; } };\n", &["-std=hcc"]),
        []
    );
    assert_eq!(
        keyword_errors("void() g = { loop { break; } };\n", &["-Thexen2"]),
        []
    );
    assert_ne!(
        keyword_errors("void() g = { loop { break; } };\n", &["-h2"]),
        []
    );
    assert_ne!(keyword_errors("void(float) g = {};\n", &["-std=qcc"]), []);
}

/// A file that binds `f` to the name `__FILE__` writes for it (FTEF-14.74).
const NAMED: &str = "void() f = :__FILE__;\n";

/// The directory the project's `progs.src` is in, a resolved path.
const DIR: &str = "/p/qc";

/// An FTEQCC project: the file its list-form `progs.src` names, the files in its directory by
/// their names, and its include directories. By default `t.qc` binds `f` to its name.
#[derive(Clone, Copy, Debug)]
struct ProjectSpec<'a> {
    compiled: &'a str,
    files: &'a [(&'a str, &'a str)],
    include_dirs: &'a [&'a str],
}

impl Default for ProjectSpec<'_> {
    fn default() -> Self {
        Self {
            compiled: "t.qc",
            files: &[("t.qc", NAMED)],
            include_dirs: &[],
        }
    }
}

/// How the semantic model is given the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    /// By the graph's input, [`ModuleInput::from_graph`].
    Graph,
    /// By their paths alone, with no names, in the graph's directory, which a path is not
    /// opened in.
    Paths,
}

/// The engine name `f` is bound to in the project `spec` read as `given` says, and the errors.
fn bound_name(spec: &ProjectSpec<'_>, given: Given) -> (Option<String>, Vec<qc_diag::Code>) {
    let dir = Path::new(DIR);
    let at = |name: &str| normalize(&dir.join(name));
    let mut loader = MemoryLoader::new();
    loader.insert(
        at("progs.src"),
        format!("progs.dat\n{}\n", spec.compiled).into_bytes(),
    );
    for (name, text) in spec.files {
        loader.insert(at(name), text.as_bytes());
    }
    let include_dirs: Vec<PathBuf> = spec.include_dirs.iter().map(PathBuf::from).collect();
    let graph = build_graph(
        &mut loader,
        &at("progs.src"),
        &[],
        &include_dirs,
        qc_syntax::Dialect::Fteqcc,
        qc_project::ModuleRules::default(),
    );
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    for (index, file) in graph.files.iter().enumerate() {
        let text = spec
            .files
            .iter()
            .find(|(name, _)| at(name) == file.path)
            .map(|(_, text)| text.as_bytes().to_vec())
            .unwrap();
        db.set_file(FileId::new(index), file.path.clone(), text);
    }
    let mut input = ModuleInput {
        include_dirs,
        ..ModuleInput::from_graph(&graph)
    };
    if given == Given::Paths {
        input.names.clear();
    }
    let errors = db
        .analyze_module(&input)
        .diagnostics()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.code)
        .collect();
    let name = db
        .expanded_decls(FileId::new(0))
        .and_then(|decls| decls.decls.iter().find(|decl| decl.name == "f"))
        .and_then(|decl| decl.literal())
        .and_then(|literal| literal.builtin_function("f"))
        .map(|function| function.name);
    (name, errors)
}

fn named(name: &str) -> (Option<String>, Vec<qc_diag::Code>) {
    (Some(name.to_owned()), Vec::new())
}

// spec FTEF-14.75: a listed file is named by its `progs.src` entry, not by the path the
// database holds it by
#[test]
fn a_listed_file_is_named_by_its_entry() {
    let spec = ProjectSpec {
        compiled: "src/a.qc",
        files: &[("src/a.qc", NAMED)],
        ..ProjectSpec::default()
    };
    assert_eq!(bound_name(&spec, Given::Graph), named("src/a.qc"));
    let (by_path, _) = bound_name(&spec, Given::Paths);
    assert!(by_path.is_some_and(|name| name != "src/a.qc"));
    assert_eq!(
        bound_name(&ProjectSpec::default(), Given::Graph),
        named("t.qc")
    );
}

// spec FTEF-14.75: an included file is named by its `#include` joined to the compiled file's
// name, beside it and in a directory a `#pragma includedir` adds
#[test]
fn an_included_file_is_named_from_the_compiled_file() {
    let nested = ProjectSpec {
        compiled: "src/a.qc",
        files: &[
            ("src/a.qc", "#include \"x/b.qh\"\n"),
            ("src/x/b.qh", "#include \"c.qh\"\n"),
            ("src/c.qh", NAMED),
        ],
        ..ProjectSpec::default()
    };
    assert_eq!(bound_name(&nested, Given::Graph), named("src/c.qh"));
    let beside = ProjectSpec {
        files: &[("src/a.qc", "#include \"x/b.qh\"\n"), ("src/x/b.qh", NAMED)],
        ..nested
    };
    assert_eq!(bound_name(&beside, Given::Graph), named("src/x/b.qh"));
    let pragma = ProjectSpec {
        files: &[
            ("src/a.qc", "#pragma includedir y\n#include \"c.qh\"\n"),
            ("src/y/c.qh", NAMED),
        ],
        ..nested
    };
    assert_eq!(bound_name(&pragma, Given::Graph), named("src/y/c.qh"));
    let dotted = ProjectSpec {
        compiled: "src/./a.qc",
        files: &[("src/a.qc", "#include \"b.qh\"\n"), ("src/b.qh", NAMED)],
        ..ProjectSpec::default()
    };
    assert_eq!(bound_name(&dotted, Given::Graph), named("src/./b.qh"));
}

// spec FTEF-14.75: a file found in an include directory is named by the directory as given
// with a `/` after it, which the preprocessor opens in the graph's directory
#[test]
fn a_file_in_an_include_directory_is_named_by_the_directory() {
    for dir in ["inc", "inc/"] {
        let spec = ProjectSpec {
            files: &[("t.qc", "#include \"c.qh\"\n"), ("inc/c.qh", NAMED)],
            include_dirs: &[dir],
            ..ProjectSpec::default()
        };
        assert_eq!(bound_name(&spec, Given::Graph), named("inc/c.qh"), "{dir}");
    }
}

// spec FTEF-14.75: a `\` in a listed name is kept, and an included file's name is joined after
// it, whichever separator the host has
#[test]
fn a_backslash_name_is_kept_and_joined_after() {
    let spec = ProjectSpec {
        compiled: "sub\\top.qc",
        files: &[("sub\\top.qc", NAMED)],
        ..ProjectSpec::default()
    };
    assert_eq!(bound_name(&spec, Given::Graph), named("sub\top.qc"));
    let spec = ProjectSpec {
        compiled: "sub\\top.qc",
        files: &[
            ("sub\\top.qc", "#include \"tab.qh\"\n"),
            ("sub\\tab.qh", NAMED),
        ],
        ..ProjectSpec::default()
    };
    assert_eq!(bound_name(&spec, Given::Graph), named("sub\tab.qh"));
}

// spec FTEF-14.94: the files a project's graph read for its build are the module's, so a
// `#datafile` of one is found
#[test]
fn the_graph_gives_its_build_files() {
    let spec = ProjectSpec {
        files: &[
            ("t.qc", "#datafile \"d.txt\" x\nvoid() f = :__FILE__;\n"),
            ("d.txt", "data\n"),
        ],
        ..ProjectSpec::default()
    };
    assert_eq!(bound_name(&spec, Given::Graph), named("t.qc"));
}

// (P2-R3 review) a file put in the Db with its path keeps it, and one given only text has none
#[test]
fn reviewer_file_paths_are_kept() {
    let mut db = Db::new();
    db.set_file(
        FileId::new(0),
        PathBuf::from("src/defs.qc"),
        b"float a;".to_vec(),
    );
    db.set_file_text(FileId::new(1), b"float b;".to_vec());
    assert_eq!(
        db.file_path(FileId::new(0)),
        Some(PathBuf::from("src/defs.qc").as_path())
    );
    assert_eq!(db.file_path(FileId::new(1)), None);
    assert_eq!(db.file_text(FileId::new(1)), b"float b;");
}

// The cases below were compiled with the pinned FTEQCC (fte-team/fteqw@f937b9d, `-Tid`) by the
// fifth P2-R3 review, and each binds `f` as the pinned FTEQCC does (`cargo xtask oracles
// builtins`, run with them added).

// spec FTEF-14.14: a paste in an argument of another macro is made before that macro reads it,
// and a variadic argument gives the engine name
#[test]
fn reviewer_a_builtin_name_made_by_a_paste_in_an_argument() {
    assert_eq!(
        fte_binding("#define E(x) #5:x\n#define F(x) E(x##_a)", "F(ex)"),
        bound(5, "ex_a")
    );
    assert_eq!(
        fte_binding("#define E(...) #5:__VA_ARGS__", "E(ex_a)"),
        bound(5, "ex_a")
    );
}

// spec FTEF-14.14: a paste whose left side is an object-like macro's name writes that name, which
// is expanded when it is read
#[test]
fn reviewer_a_pasted_macro_name_expands_into_the_builtin() {
    assert_eq!(
        fte_binding("#define Q #5\n#define E(x) Q##x", "E(:ex_a)"),
        bound(5, "ex_a")
    );
}

// spec FTEF-14.17: a macro given its own name as an argument is not expanded again in its own
// chunk, so the name is the engine name
#[test]
fn reviewer_a_macro_s_own_name_in_its_argument_is_the_engine_name() {
    assert_eq!(fte_binding("#define E(x) #5:x", "E(E)"), bound(5, "E"));
}

// spec FTEF-14.31: `#a` writes the argument's text, so a built-in constant in it is its name, not
// its value
#[test]
fn reviewer_a_stringified_built_in_constant_is_its_name() {
    assert_eq!(
        fte_binding("#define S(a) #a", ":S(__LINE__)"),
        bound(0, "__LINE__")
    );
}

// spec FTEF-14.29: a function-like macro an argument names, whose `(` comes after the expansion
// ends, is not called (FTEF-14.29), so `f` is not bound
#[test]
fn reviewer_a_call_after_the_expansion_ends_binds_nothing() {
    let (errors, function) = fte_binding("#define E(x) x\n#define G(x) #5:x", "E(G)(ex_a)");
    assert!(!errors.is_empty());
    assert_eq!(function, None);
}

// The cases below are the fourth P2-R2 and fifth P2-R3 reviews' (P2-80 to P2-84), each with the
// outcome the pinned FTEQCC gives, as `cargo xtask oracles builtins` records it.

/// Whether `defines` then `void() f = USE;` is refused, as FTEQCC refuses it.
fn refused(defines: &str, use_: &str) -> bool {
    !fte_binding(defines, use_).0.is_empty()
}

// spec FTEF-14.22: an argument ends at a `,` or `)` in a character constant or a comment, and a
// string ending in `\` runs on past its `"`
#[test]
fn reviewer_arguments_end_where_fteqcc_s_scanner_ends_them() {
    assert!(refused("#define E(n) :n", "E(',')"));
    assert!(refused("#define M(x) x", "M(#5 /* ) */)"));
    assert!(refused("#define E(n) n", "E(:\"ex\\\\\")"));
    assert_eq!(fte_binding("#define S(a) #a", ":S(e'x)"), bound(0, "e'x"));
}

// spec FTEF-14.27: a built-in constant an argument copies takes the place of the white space and
// `//` comment before it, at the line of the use's `)`
#[test]
fn reviewer_a_copied_line_number_touches_the_hash() {
    assert_eq!(
        fte_binding("#define E(n) n", "E(# __LINE__)"),
        bound(2, "f")
    );
    assert_eq!(
        fte_binding("#define E(n) n", "E(#//\n__LINE__)"),
        bound(3, "f")
    );
    assert_eq!(
        fte_binding("#define K(x) x", "K(#\n__LINE__)"),
        bound(3, "f")
    );
}

// spec FTEF-14.24: a stored body drops its comments and continuations, its quote flag flips at an
// escaped `"`, and a parameter named twice is refused
#[test]
fn reviewer_bodies_are_stored_as_fteqcc_stores_them() {
    assert_eq!(
        fte_binding("#define M(x) x\n#define K M /**/ (#5)", "K"),
        bound(5, "f")
    );
    assert_eq!(
        fte_binding("#define M(x) x\n#define K M \\\n(#5)", "K"),
        bound(5, "f")
    );
    assert!(refused("#define N :\"ex\\\"_a//\"", "N"));
    assert!(refused("#define E(n, n) n", "E(#5, 6)"));
}

// spec FTEF-14.26: `__VA_COUNT__` is FTEQCC's count and `,##__VA_ARGS__` with no variadic
// argument takes away the `,`
// spec FTEF-15.8: a declaration's declarators may end with a `,`
#[test]
fn reviewer_variadic_macros_count_and_paste_as_fteqcc_does() {
    assert_eq!(
        fte_binding("#define V(...) :__VA_COUNT__", "V(a, b)"),
        bound(1, "f")
    );
    assert!(refused("#define V(a, ...) #5:__VA_COUNT__", "V(a, b)"));
    assert_eq!(
        fte_binding("#define V(a, ...) a,##__VA_ARGS__", "V(#5)"),
        bound(5, "f")
    );
    assert_eq!(
        fte_binding("#define E(...) #5 __VA_ARGS__", "E(, )"),
        bound(5, "f")
    );
}
