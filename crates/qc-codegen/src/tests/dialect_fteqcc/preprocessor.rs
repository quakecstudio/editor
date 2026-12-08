// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-14 Preprocessor directives and macros: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-14.

use std::io::Cursor;
use std::path::PathBuf;

use qc_preproc::{BuildFile, FileKind};
use qc_progs::opcode::Opcode::StoreF;
use qc_progs::{ProgsFile, Statement};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::{Etype, Slot};
use qs_vfs::zip::Zip;

use crate::tests;
use crate::tests::fixtures::fteqcc::names_in;
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::fixtures::merge::{bytes, progs};
use crate::tests::fixtures::states::states;
use crate::tests::{
    body, compile_fteqcc, fte_files, fte_progs, global, immediate, immediate_string, string, words,
};
use crate::{CompileError, Compiled, Embedded, Sources, compile_module};

// spec FTEF-14.82: `__FUNC__` and `__func__` are the string of the function's name, a member
// function's `CLASS::NAME`, through a macro too, and "<NO FUNCTION>" outside every function
#[test]
fn the_function_name_constant_is_the_functions_name() {
    for target in ["#pragma target fte\n", ""] {
        let p = fte_progs(&format!(
            "{target}entity self;\nvoid end_sys_globals;\n.float modelindex;\n\
             void end_sys_fields;\nfloat x;\n\
             void(string s) say = #1;\nfloat(string s) strlen = #2;\n\
             #define LOG() say(__FUNC__)\n\
             string outside = __FUNC__;\n\
             class T {{ virtual void() Tick; }};\n\
             void() T::Tick = {{ LOG(); say(__func__); }};\n\
             void() plain = {{ LOG(); say(\"plain\"); x = strlen(__FUNC__); say(outside); }};\n\
             void(T t) use = {{ t.Tick(); plain(); }};\n"
        ));
        let said = |function: &str| -> Vec<i32> {
            let say = global(&p, "say");
            body(&p, function)
                .windows(2)
                .filter(|pair| pair[1].a == say || pair[0].a == say)
                .map(|pair| {
                    if pair[0].a == say {
                        pair[0].b
                    } else {
                        pair[0].a
                    }
                })
                .collect()
        };
        let method = immediate_string(&p, "T::Tick");
        assert!(said("T::Tick").contains(&method), "{target}");
        assert!(
            said("plain").contains(&immediate_string(&p, "plain")),
            "{target}"
        );
        let outside = usize::try_from(global(&p, "outside")).unwrap();
        let text = i32::try_from(p.globals[outside].bits()).unwrap();
        assert_eq!(string(&p, text), "<NO FUNCTION>", "{target}");
        let folded = body(&p, "plain")
            .into_iter()
            .find(|s| s.op == u32::from(StoreF.number()) && s.b == global(&p, "x"))
            .unwrap();
        assert_eq!(folded.a, immediate(&p, 5.0), "strlen of the name folds");
    }
}

// spec FTEF-14.81: `__FUNC__` beside a string literal, or another of itself, is a part of the
// one string they make: the function's name inside one, `<NO FUNCTION>` outside
#[test]
fn func_beside_a_string_is_part_of_it() {
    let p = fte_progs(
        "void end_sys_globals;\nvoid end_sys_fields;\nstring s;\nstring g = \"g:\" __FUNC__;\n\
         void() fname = { s = \"pre:\" __FUNC__; s = __FUNC__ \":post\"; \
         s = \"a\" __func__ \"b\"; s = __FUNC__ __FUNC__; s = __FUNC__; };\n",
    );
    let text = |ofs: i32| {
        let word = i32::try_from(words(&p, ofs, 1)[0]).unwrap();
        tests::string(&p, word)
    };
    let stored: Vec<String> = body(&p, "fname")
        .iter()
        .take(5)
        .map(|s| text(s.a))
        .collect();
    assert_eq!(
        stored,
        ["pre:fname", "fname:post", "afnameb", "fnamefname", "fname"]
    );
    assert_eq!(text(global(&p, "g")), "g:<NO FUNCTION>");
}

// spec FTEF-14.81: a constant fold reads the joined string, and inside a function a constant's
// initialiser that joins `__FUNC__` is not written; spec FTEF-6.55: a small store is written
// only where the target stores at an offset
#[test]
fn a_fold_reads_the_string_joined_with_func() {
    let p = fte_progs(
        "void end_sys_globals;\nvoid end_sys_fields;\nfloat x; float y;\n\
         float(string s) strlen = #2;\n\
         void() plain = { x = strlen(\"pre:\" __FUNC__); y = sizeof(\"ab\" __FUNC__); };\n",
    );
    let f = body(&p, "plain");
    assert_eq!(f[0].a, immediate(&p, 9.0));
    assert_eq!(f[1].a, immediate(&p, 8.0));
    assert!(
        compile_fteqcc(
            "void(string s) say = #1;\n\
             void() g = { const string cs = \"C:\" __FUNC__; say(cs); };\n"
        )
        .is_err()
    );
    assert!(
        compile_fteqcc(
            "typedef struct { __int8 a; } s_t;\ns_t g;\nvoid(s_t *p) f = { *p = g; };\n"
        )
        .is_err()
    );
}

// spec FTEF-14.81: `__FUNC__` is read as a string, the function's name, as an argument or a value;
// a string definition is read as itself.
#[test]
fn function_names_lower() {
    let source = "void(string a, string b) ne = #1; string s;\n\
         void() t1 = { ne(__FUNC__, \"x\"); }; void() t2 = { s = __FUNC__; };\n\
         void() t3 = { local string l = __FUNC__; s = l; };\n\
         const string K = \"k\"; string V = \"v\"; void() t4 = { ne(K, V); s = K; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
    }
}

/// The progs every case merges.
const BASE: &str = "void() foo = #1;\nfloat x;\n.float health;\nvector v;\n\
                    void() bar = { x = 3; foo(); };\n";

/// `top.qc`, compiled under the FTEQCC profile with the build's files `files`.
fn merge_build(top: &str, files: &[(&str, Vec<u8>)]) -> Result<Compiled, CompileError> {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("top.qc"),
        top.as_bytes().to_vec(),
    );
    let mut input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    for (name, bytes) in files {
        input.build_files.insert(PathBuf::from(name), bytes.clone());
    }
    compile_module(&mut db, &input, |_| "top.qc".to_owned())
}

/// `top.qc` built over `base.dat`, [`BASE`]'s progs.
fn merged(top: &str) -> Result<Compiled, CompileError> {
    merge_build(top, &[("base.dat", bytes(&base()))])
}

/// [`BASE`]'s progs.
fn base() -> ProgsFile {
    fte_files(&[("base.qc", BASE)])
}

/// The messages of a build that must fail.
fn messages(result: Result<Compiled, CompileError>) -> Vec<String> {
    match result {
        Ok(_) => panic!("compiled"),
        Err(CompileError::Diagnostics(diagnostics)) => diagnostics
            .into_iter()
            .map(|d| d.diagnostic.message)
            .collect(),
        Err(other) => panic!("{other:?}"),
    }
}

/// The global definition named `name`, if the progs writes one.
fn gdef<'p>(progs: &'p ProgsFile, name: &str) -> Option<&'p qc_progs::Def> {
    progs
        .global_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
}

// spec FTEF-14.93: the program starts from the merged progs: its strings, its functions, its
// fields' size and its globals, then its statements with a `DONE` after them, and what the
// program adds follows them
#[test]
fn a_merge_starts_from_the_merged_tables() {
    let base = base();
    let out = progs(merged(
        "#merge \"base.dat\"\nfloat x;\nvoid() baz = { x = x + 1; };\n",
    ));
    assert!(out.strings.starts_with(&base.strings));
    assert_eq!(out.functions[..base.functions.len()], base.functions[..]);
    assert_eq!(out.statements[..base.statements.len()], base.statements[..]);
    assert_eq!(out.statements[base.statements.len()], Statement::default());
    assert_eq!(out.globals[..base.globals.len()], base.globals[..]);
    assert_eq!(out.entityfields, base.entityfields);
    let baz = tests::function(&out, "baz");
    assert_eq!(
        usize::try_from(baz.first_statement).unwrap(),
        base.statements.len() + 1
    );
    // The claimed `x` is the merged one, at its offset.
    assert_eq!(global(&out, "x"), global(&base, "x"));
}

// spec FTEF-14.93: a function made before the `#merge`, or a progs merged, is "used too late";
// a global declared before it is not
#[test]
fn a_merge_after_a_function_is_too_late() {
    let too_late = "#merge used too late. It must be used before any other definitions.";
    assert_eq!(
        messages(merged("void() f = {};\n#merge \"base.dat\"\n")),
        [too_late]
    );
    assert_eq!(
        messages(merged("void() f = #2;\n#merge \"base.dat\"\n")),
        [too_late]
    );
    assert_eq!(
        messages(merged("#merge \"base.dat\"\n#merge \"base.dat\"\n")),
        [too_late]
    );
    progs(merged("float y;\n#merge \"base.dat\"\n"));
}

// spec FTEF-14.93: a file the build does not hold is "Couldn't open file NAME", and a progs of
// a version FTEQCC does not merge its refusal
#[test]
fn a_merge_of_no_progs_is_refused() {
    assert_eq!(
        messages(merged("#merge \"none.dat\"\n")),
        ["Couldn't open file none.dat"]
    );
    let wide = ProgsFile {
        format: qc_progs::Format::Fte32,
        ..ProgsFile::default()
    };
    assert_eq!(
        messages(merge_build(
            "#merge \"w.dat\"\n",
            &[("w.dat", bytes(&wide))]
        )),
        ["32bit versions not supported: w.dat"]
    );
}

// spec FTEF-14.95: an expression does not find a merged definition no declaration has claimed
#[test]
fn an_unclaimed_definition_is_not_found() {
    assert_eq!(
        messages(merged("#merge \"base.dat\"\nvoid() g = { x = 2; };\n")),
        ["Unknown value \"x\"."]
    );
}

// spec FTEF-14.95: a claim of another basic type is "Type mismatch on redeclaration"; a field's
// basic type is the field's, whatever it holds
#[test]
fn a_claim_keeps_the_basic_type() {
    let messages = messages(merged("#merge \"base.dat\"\nstring x;\n"));
    assert_eq!(
        messages.first().map(String::as_str),
        Some("Type mismatch on redeclaration of x. Basic types are different.")
    );
    progs(merged("#merge \"base.dat\"\n.string health;\n"));
}

// spec FTEF-14.95: a claimed definition holds the merged value: a body for a merged function
// is a redeclaration of its body, a builtin number or a value other than its own incompatible,
// and `__wrap` and `__weak` take it as initialised
#[test]
fn a_claim_holds_the_merged_value() {
    assert_eq!(
        messages(merged("#merge \"base.dat\"\nvoid() bar = {};\n")),
        [
            "redeclaration of function body",
            "incompatible redeclaration"
        ]
    );
    assert_eq!(
        messages(merged("#merge \"base.dat\"\nvoid() foo = #2;\n")),
        ["incompatible redeclaration"]
    );
    assert_eq!(
        messages(merged("#merge \"base.dat\"\nfloat x = 5;\n")),
        ["incompatible redeclaration"]
    );
    progs(merged(
        "#merge \"base.dat\"\nvoid() foo = #1;\nfloat x = 0;\n",
    ));
    let wrapped = progs(merged(
        "#merge \"base.dat\"\n__wrap void() bar = { prior(); };\n__weak void() bar = {};\n",
    ));
    let names: Vec<String> = wrapped
        .functions
        .iter()
        .map(|f| string(&wrapped, f.s_name))
        .collect();
    assert!(names.iter().any(|n| n == "prior*bar"), "{names:?}");
}

// spec FTEF-14.95: an unclaimed merged definition keeps its record, with the type it was merged
// with and its offset
#[test]
fn an_unclaimed_definition_keeps_its_record() {
    let base = base();
    let out = progs(merged("#merge \"base.dat\"\n"));
    for name in ["x", "v", "health", "bar"] {
        let (ours, theirs) = (gdef(&out, name).unwrap(), gdef(&base, name).unwrap());
        assert_eq!(
            (ours.type_bits, ours.ofs),
            (theirs.type_bits, theirs.ofs),
            "{name}"
        );
    }
    let field = |p: &ProgsFile| {
        p.field_defs
            .iter()
            .find(|d| string(p, d.s_name) == "health")
            .map(|d| (d.type_bits, d.ofs))
    };
    assert_eq!(field(&out), field(&base));
}

// spec FTEF-14.95: a merged function with no global (`QCC_MergeUnstrip`) takes one, holding its
// number, only when a declaration claims it
#[test]
fn a_stripped_function_takes_a_global_when_claimed() {
    let mut stripped = base();
    stripped
        .global_defs
        .retain(|d| string(&base(), d.s_name) != "bar");
    let files = [("base.dat", bytes(&stripped))];
    let unclaimed = progs(merge_build("#merge \"base.dat\"\n", &files));
    assert!(gdef(&unclaimed, "bar").is_none());
    let claimed = progs(merge_build(
        "#merge \"base.dat\"\nvoid() bar;\nvoid() g = { bar(); };\n",
        &files,
    ));
    let number = claimed
        .functions
        .iter()
        .position(|f| string(&claimed, f.s_name) == "bar")
        .unwrap();
    let ofs = usize::try_from(global(&claimed, "bar")).unwrap();
    assert_eq!(claimed.globals[ofs].bits(), u32::try_from(number).unwrap());
}

// spec FTEF-14.94: the FTEQCC profile's output ends with the zip's end record alone when it
// carries no file, its offset where it stands; the vanilla profile's carries nothing
#[test]
fn no_data_file_is_an_end_record() {
    let compiled = merge_build("void() f = {};\n", &[]).unwrap();
    let top = BuildFile {
        name: b"top.qc".to_vec(),
        bytes: b"void() f = {};\n".to_vec(),
    };
    assert_eq!(
        compiled.embedded,
        Embedded::Zip {
            files: vec![(FileKind::Code, top)],
            sources: Sources::Omitted,
        }
    );
    let mut out = vec![7; 40];
    compiled.embedded.append_to(&mut out).unwrap();
    let mut record = vec![0x50, 0x4b, 0x05, 0x06];
    record.extend([0; 12]);
    record.extend(40_u32.to_le_bytes());
    record.extend([0; 2]);
    assert_eq!(out[40..], record[..]);
    let vanilla = tests::compile_source("void() f = {};\n").unwrap();
    assert_eq!(vanilla.embedded, Embedded::Nothing);
    let mut out = vec![7; 40];
    vanilla.embedded.append_to(&mut out).unwrap();
    assert_eq!(out, [7; 40]);
}

// spec FTEF-14.94: the data files are a zip after the progs, the latest added first, each
// deflated with its CRC, every offset from the start of the output; a file that is not there is
// "failed to find file NAME"
#[test]
fn data_files_are_a_zip_after_the_progs() {
    let files = [
        ("a.txt", b"first file\n".to_vec()),
        ("b.bin", (0..=255).collect::<Vec<u8>>().repeat(4)),
    ];
    let compiled = merge_build(
        "#datafile \"a.txt\" x\n#datafile \"b.bin\" x\nvoid() f = {};\n",
        &files,
    )
    .unwrap();
    let Embedded::Zip { files: listed, .. } = &compiled.embedded else {
        panic!("{:?}", compiled.embedded);
    };
    let names: Vec<&[u8]> = listed.iter().map(|(_, f)| &f.name[..]).collect();
    assert_eq!(names, [&b"b.bin"[..], b"a.txt", b"top.qc"]);
    let mut out = bytes(&compiled.progs);
    let progs_len = out.len();
    compiled.embedded.append_to(&mut out).unwrap();
    assert!(out.len() > progs_len);
    let mut zip = Zip::open(Cursor::new(out)).unwrap();
    assert_eq!(zip.names().collect::<Vec<_>>(), ["b.bin", "a.txt"]);
    for (name, data) in &files {
        assert_eq!(zip.read(name).unwrap().as_ref(), Some(data), "{name}");
    }
    assert_eq!(
        messages(merge_build("#datafile \"none\" x\nvoid() f = {};\n", &[])),
        ["failed to find file none"]
    );
}

/// A progs whose definitions take every kind of record: a vector global, a vector field and its
/// components, and an integer.
const WIDE: &str = "entity self;\nvoid() foo = #1;\nfloat x;\n.float health;\nvector v;\n\
                    .vector org;\nint i;\nvoid() bar = { x = 3; foo(); v = self.org; i = 2; };\n";

/// `top.qc` built over `wide.dat`, [`WIDE`]'s progs.
fn over_wide(top: &str) -> Result<Compiled, CompileError> {
    let wide = fte_files(&[("wide.qc", WIDE)]);
    merge_build(top, &[("wide.dat", bytes(&wide))])
}

// spec FTEF-14.95: a merged vector makes its components, at its offsets in turn, which a
// declaration claims; the progs's own component records are passed over, and a global
// vector's components are written with no record
#[test]
fn merged_vectors_make_their_components() {
    let wide = fte_files(&[("wide.qc", WIDE)]);
    let out = progs(over_wide("#merge \"wide.dat\"\n"));
    let names: Vec<String> = out
        .global_defs
        .iter()
        .map(|d| string(&out, d.s_name))
        .collect();
    assert!(!names.iter().any(|n| n == "v_x"), "{names:?}");
    let field = |p: &ProgsFile, name: &str| {
        p.global_defs
            .iter()
            .filter(|d| string(p, d.s_name) == name)
            .map(|d| i32::try_from(d.ofs).unwrap())
            .collect::<Vec<_>>()
    };
    let org = global(&wide, "org");
    assert_eq!(field(&out, "org_y"), [org + 1, global(&wide, "org_y")]);
    let claimed = progs(over_wide(
        "#merge \"wide.dat\"\nfloat v_y;\nvoid() g = { v_y = 2; };\n",
    ));
    let store = tests::body(&claimed, "g")[0];
    assert_eq!(store.b, global(&wide, "v") + 1);
}

// spec FTEF-14.95: a merged vector's components are found with no declaration, a global one's
// keep no record when declared again, and a whole definition is found only by a declaration
#[test]
fn merged_components_are_found_with_no_declaration() {
    let wide = fte_files(&[("wide.qc", WIDE)]);
    // Read from the pinned FTEQCC over the same progs.
    let read = progs(over_wide(
        "#merge \"wide.dat\"\nentity e;\nfloat q;\nvoid() g = { q = v_x; q = e.org_y; };\n",
    ));
    let main = tests::body(&read, "g");
    assert_eq!(main[0].a, global(&wide, "v"));
    assert_eq!(main[1].b, global(&wide, "org") + 1);
    let declared = progs(over_wide(
        "#merge \"wide.dat\"\nfloat v_y;\nvoid() g = { v_y = 2; };\n",
    ));
    assert!(
        !declared
            .global_defs
            .iter()
            .any(|d| string(&declared, d.s_name) == "v_y"),
        "v_y has a record"
    );
    assert_eq!(
        messages(over_wide("#merge \"wide.dat\"\nvector v_x;\n")),
        ["Type mismatch on redeclaration of v_x. vector, should be float"]
    );
    assert_eq!(
        messages(over_wide(
            "#merge \"wide.dat\"\nentity e;\nfloat q;\nvoid() g = { q = e.health; };\n"
        )),
        ["Unknown field \"health\" in class \"entity\""]
    );
}

// spec FTEF-14.95: the progs's own records of a vector field's components, which follow it at
// its offsets, are passed over, so each component has one record of each kind
#[test]
fn a_merged_vector_fields_component_records_are_passed_over() {
    // [`WIDE`]'s progs laid out as the pinned FTEQCC writes it: the vector field's global is
    // three words, holding its three field offsets, at which its components' records follow it.
    let mut wide = fte_files(&[("wide.qc", WIDE)]);
    let org = u32::try_from(global(&wide, "org")).unwrap();
    let first = wide.globals[usize::try_from(org).unwrap()];
    let at = |wide: &ProgsFile, name: &str| {
        wide.global_defs
            .iter()
            .position(|d| string(wide, d.s_name) == name)
            .unwrap()
    };
    for (word, name) in (0..).zip(["org_x", "org_y", "org_z"]) {
        let record = at(&wide, name);
        wide.global_defs[record].ofs = org + word;
        wide.globals[usize::try_from(org + word).unwrap()] = Slot::from_bits(first.bits() + word);
    }
    let out = progs(merge_build(
        "#merge \"wide.dat\"\n",
        &[("wide.dat", bytes(&wide))],
    ));
    for name in ["org_x", "org_y", "org_z"] {
        let globals = out
            .global_defs
            .iter()
            .filter(|d| string(&out, d.s_name) == name)
            .count();
        let fields = out
            .field_defs
            .iter()
            .filter(|d| string(&out, d.s_name) == name)
            .count();
        assert_eq!((globals, fields), (1, 1), "{name}");
    }
}

// spec FTEF-14.95: a record at a vector field's word that is a float global, not a field, is
// not one of its components, even when the word holds a float field's offset
#[test]
fn a_float_global_at_a_vector_fields_word_is_not_its_component() {
    let mut wide = fte_files(&[("wide.qc", WIDE)]);
    let org = u32::try_from(global(&wide, "org")).unwrap();
    let first = wide.globals[usize::try_from(org).unwrap()];
    let record = wide
        .global_defs
        .iter()
        .position(|d| string(&wide, d.s_name) == "org_x")
        .unwrap();
    wide.global_defs[record].ofs = org;
    wide.global_defs[record].type_bits = u32::from(Etype::Float.number());
    wide.globals[usize::try_from(org).unwrap()] = first;
    let out = progs(merge_build(
        "#merge \"wide.dat\"\n",
        &[("wide.dat", bytes(&wide))],
    ));
    let named = |name: &str| {
        out.global_defs
            .iter()
            .filter(|d| string(&out, d.s_name) == name)
            .map(|d| d.type_bits)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        named("org_x"),
        [
            u32::from(Etype::Field.number()),
            u32::from(Etype::Float.number())
        ]
    );
}

// spec FTEF-14.95: a merged integer is claimed by an integer, not a float
#[test]
fn a_merged_integer_keeps_its_type() {
    progs(over_wide(
        "#merge \"wide.dat\"\nint i;\nvoid() g = { i = 3; };\n",
    ));
    assert_eq!(
        messages(over_wide("#merge \"wide.dat\"\nfloat i;\n")),
        ["Type mismatch on redeclaration of i. Basic types are different."]
    );
}

// spec FTEF-14.95: a global claimed with a value is a constant, which a body assigns to with a
// warning
#[test]
fn a_claimed_initialised_global_is_constant() {
    let compiled =
        over_wide("#merge \"wide.dat\"\nfloat x = 0;\nvoid() g = { x = 2; };\n").unwrap();
    let warnings: Vec<String> = compiled
        .warnings
        .iter()
        .map(|w| w.diagnostic.message.clone())
        .collect();
    assert!(
        warnings.iter().any(|w| w == "Assignment to constant x"),
        "{warnings:?}"
    );
}

// spec FTEF-14.94: the embedded files' error says what does not fit
#[test]
fn the_embed_error_says_what_does_not_fit() {
    assert_eq!(
        crate::EmbedError::TooLarge.to_string(),
        "the embedded files do not fit a zip"
    );
}

// spec FTEF-14.88: under `#pragma framerate 20` a state sets `frame`, `think` and `nextthink =
// time + 0.05` itself; at 10, Quake's own rate, it is `OP_STATE` again
#[test]
fn a_frame_rate_other_than_the_engines_writes_the_state_out() {
    let p = states(
        "#pragma framerate 20\nvoid() g = [2, a] {};\nvoid() h = [++ 1 .. 5] {};\n\
         #pragma framerate 10\nvoid() i = [2, a] {};\n",
    );
    assert_eq!(
        names_in(&p, "g"),
        [
            "FLDADDRESS",
            "STOREP_F",
            "FLDADDRESS",
            "STOREP_FNC",
            "ADD_F",
            "FLDADDRESS",
            "STOREP_F"
        ]
    );
    let g = body(&p, "g");
    assert_eq!((g[0].a, g[0].b), (global(&p, "self"), global(&p, "frame")));
    assert_eq!((g[1].a, g[1].b), (immediate(&p, 2.0), g[0].c));
    assert_eq!((g[3].a, g[3].b), (global(&p, "a"), g[2].c));
    assert_eq!((g[4].a, g[4].b), (global(&p, "time"), immediate(&p, 0.05)));
    assert_eq!(
        (g[5].b, g[6].a, g[6].b),
        (global(&p, "nextthink"), g[4].c, g[5].c)
    );
    let h = names_in(&p, "h");
    assert_eq!(h.len(), 18);
    assert_eq!(
        &h[11..],
        [
            "FLDADDRESS",
            "STOREP_F",
            "FLDADDRESS",
            "STOREP_FNC",
            "ADD_F",
            "FLDADDRESS",
            "STOREP_F"
        ]
    );
    assert_eq!(names_in(&p, "i"), ["STATE"]);
}

// spec FTEF-14.88: on a Hexen II target the engine's rate is 20, so 20 keeps `OP_STATE` and 10
// writes the state out at 0.1
#[test]
fn hexen2s_engine_rate_is_20() {
    let p = states(
        "#pragma target h2\n#pragma framerate 20\nvoid() g = [2, a] {};\n\
         #pragma framerate 10\nvoid() i = [2, a] {};\n",
    );
    assert_eq!(names_in(&p, "g"), ["STATE"]);
    let i = body(&p, "i");
    assert_eq!(names_in(&p, "i").len(), 7);
    assert_eq!(i[4].b, immediate(&p, 0.1));
}
