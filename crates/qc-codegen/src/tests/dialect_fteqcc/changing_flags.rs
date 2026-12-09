// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-21 Flags that change in the middle of a file: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-21.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use qc_preproc::BuildFile;
use qc_progs::opcode::Opcode;
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::PROGS_OFS_PARM0;
use qs_vfs::zip::Zip;

use crate::tests;
use crate::tests::fixtures::dumps::{dump, dump_build};
use crate::tests::fixtures::merge::bytes;
use crate::tests::{body, fte_progs, global, immediate, immediate_vector, st, words};
use crate::{Compiled, DumpFile, compile_module};

/// Macros, a typedef, fields, autocvars, a translated global, a prototype and two bodies.
const FIRST: &str = "void(string s) precache_sound = #19;
.float health;
.vector origin;
float autocvar_sv_x = 3; // a cvar
string autocvar_name = \"bob\";
vector autocvar_v = '1 2 3';
float g;
string dotranslate_hi = \"hello\\n\\\"there\\\"\";
#define MAC 1
typedef float myfloat;
void(float a) helper;
void() main = { local float l; l = MAC; precache_sound(\"a.wav\"); };
void(float a) helper = { g = a; };
";

/// Five macros, a static, comments, `_()`, the precache blocks and a body on its own line.
const SECOND: &str = "void(string s) precache_sound = #19;
void(string s) precache_sound2 = #19;
void(string s) precache_model = #20;
void(entity e, string m) setmodel = #3;
entity self;
void(string s) print = #1;
#define ALPHA 1
#define BETA 2
#define GAMMA 3
#define DELTA 4
#define ZETA 5
static float hidden; // hidden one
string dotranslate_a = \"one\"; // first
// second
string dotranslate_b = \"two\\ttabs\";
float autocvar_c = 2; /* block note */
void() main =
{
\tlocal float k;
\tk = ALPHA + BETA + GAMMA + DELTA + ZETA;
\tprecache_sound(\"b.wav\");
\tprecache_sound2(\"c.wav\");
\tprecache_sound(\"c.wav\");
\tprecache_model(\"*1\");
\tprecache_model(\"m.mdl\");
\tsetmodel(self, \"u.mdl\");
\tprint(_(\"lit\"));
};
";

/// Every dump flag.
const ALL: [&str; 7] = [
    "-Fdumpfields",
    "-Fdumpsymbols",
    "-Fdumpautocvars",
    "-Fdumplocalisation",
    "-Fdumptags",
    "-Fdumpopcodes",
    "-Fdumpfilenames",
];

// spec FTEF-21.41: with no dump flag nothing is written beside the output and nothing printed
#[test]
fn no_flag_writes_no_dump() {
    let compiled = dump_build(FIRST, &[]);
    assert!(compiled.dumps.is_empty());
    assert_eq!(compiled.file_lists, None);
}

// spec FTEF-21.41: each file is the output's name, a `.` and the dump's suffix, written in
// `QCC_WriteData`'s order
#[test]
fn dumps_are_named_after_the_output_in_order() {
    let compiled = dump_build(FIRST, &ALL);
    let files: Vec<DumpFile> = compiled.dumps.iter().map(|dump| dump.file).collect();
    assert_eq!(
        files,
        [
            DumpFile::Fields,
            DumpFile::Symbols,
            DumpFile::AutoCvars,
            DumpFile::Localisation,
            DumpFile::Tags,
            DumpFile::Opcodes,
        ]
    );
    let names: Vec<PathBuf> = files
        .iter()
        .map(|file| file.path(Path::new("out/progs.dat")))
        .collect();
    let expected = ["fld", "sym", "cfg", "pot", "tags", "op.inc"]
        .map(|suffix| PathBuf::from(format!("out/progs.dat.{suffix}")));
    assert_eq!(names, expected);
}

// spec FTEF-21.41: a dump flag is read once every file is, so a `#pragma` turns one on
#[test]
fn a_pragma_writes_a_dump() {
    let compiled = dump_build(&format!("{FIRST}#pragma flag enable dumpfields\n"), &[]);
    assert!(dump(&compiled, DumpFile::Fields).is_some());
    assert!(dump(&compiled, DumpFile::Symbols).is_none());
}

// spec FTEF-21.41: `dumpfields` writes each field record's offset, basic type and name
#[test]
fn fields_as_the_oracle_writes_them() {
    let compiled = dump_build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Fields).unwrap(),
        "    0 : (void) \n    0 : (float) health\n    1 : (vector) origin\n    1 : (float) \
         origin_x\n    2 : (float) origin_y\n    3 : (float) origin_z\n"
    );
}

// spec FTEF-21.41: `dumpsymbols` writes each global but an immediate and a component, `data`
// when initialised, and its bytes
#[test]
fn symbols_as_the_oracle_writes_them() {
    let compiled = dump_build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Symbols).unwrap(),
        "data           4 precache_sound\ndata           4 health\ndata          12 origin\n\
         data           4 autocvar_sv_x\ndata           4 autocvar_name\ndata          12 \
         autocvar_v\nbss            4 g\ndata           4 dotranslate_hi\ndata           4 \
         helper\ndata           4 main\n"
    );
    let compiled = dump_build(SECOND, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Symbols).unwrap(),
        "data           4 precache_sound\ndata           4 precache_sound2\ndata           4 \
         precache_model\ndata           4 setmodel\nbss            4 self\ndata           4 \
         print\nbss            4 hidden\ndata           4 dotranslate_a\ndata           4 \
         dotranslate_b\ndata           4 autocvar_c\ndata           4 main\nbss            4 \
         _\ndata           4 dotranslate_1\n"
    );
}

// spec FTEF-21.41: `dumpautocvars` writes a `set` of each autocvar's value by its type, with
// the comment after its declaration
#[test]
fn autocvars_by_type_with_their_comments() {
    let compiled = dump_build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::AutoCvars).unwrap(),
        "set sv_x\t3\t//a cvar\nset name\t\"bob\"\nset v\t\"1 2 3\"\nset v_x\t1\nset v_y\t2\n\
         set v_z\t3\n"
    );
    let compiled = dump_build(SECOND, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::AutoCvars).unwrap(),
        "set c\t2\t// block note \n"
    );
}

// spec FTEF-21.41: an autocvar the `autocvar` intrinsic declares takes the description its call
// gives, and a type `QCC_DumpAutoCvars` has no case for is commented out
#[test]
fn an_autocvar_call_describes_it() {
    let source = "entity autocvar_e;\nvoid() main = { local float f; \
                  f = autocvar(speed, 5, \"how fast\"); };\n";
    let compiled = dump_build(source, &["-Fdumpautocvars"]);
    assert_eq!(
        dump(&compiled, DumpFile::AutoCvars).unwrap(),
        "//set e\t ?\nset speed\t5\t//how fast\n"
    );
    assert_eq!(
        dump_build(source, &["-Fdumpsymbols"]).dumps[0].bytes,
        b"bss            4 autocvar_e\ndata           4 main\nbss            4 autocvar\n\
          data           4 autocvar_speed\n"
    );
}

// spec FTEF-21.41: `dumplocalisation` writes each `dotranslate_` string as a gettext entry: its
// comment, where it was made, its text escaped and split after each line feed
#[test]
fn localisation_as_the_oracle_writes_it() {
    let compiled = dump_build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Localisation).unwrap(),
        "#: t.qc:8\nmsgid \"hello\\n\"\n\"\\\"there\\\"\"\nmsgstr \"\"\n\n"
    );
    let compiled = dump_build(SECOND, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Localisation).unwrap(),
        "#. first\n#: t.qc:13\nmsgid \"one\"\nmsgstr \"\"\n\n#: t.qc:15\nmsgid \"two\\ttabs\"\n\
         msgstr \"\"\n\n#: t.qc:27\nmsgid \"lit\"\nmsgstr \"\"\n\n"
    );
}

// spec FTEF-21.41: `dumptags` writes the macros in the macro table's order, the types, then
// each definition at the line it was made, a body's function at its body, with its scope
#[test]
fn tags_as_the_oracle_writes_them() {
    let compiled = dump_build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Tags).unwrap(),
        "MAC\tt.qc\t9;\"\td\nmyfloat\tt.qc\t10;\"\tt\nprecache_sound\tt.qc\t1;\"\tp\n\
         health\tt.qc\t2;\"\tv\norigin\tt.qc\t3;\"\tv\norigin_x\tt.qc\t3;\"\tv\n\
         origin_y\tt.qc\t3;\"\tv\norigin_z\tt.qc\t3;\"\tv\nautocvar_sv_x\tt.qc\t4;\"\tv\n\
         autocvar_name\tt.qc\t5;\"\tv\nautocvar_v\tt.qc\t6;\"\tv\nautocvar_v_x\tt.qc\t6;\"\tv\n\
         autocvar_v_y\tt.qc\t6;\"\tv\nautocvar_v_z\tt.qc\t6;\"\tv\ng\tt.qc\t7;\"\tv\n\
         dotranslate_hi\tt.qc\t8;\"\tv\nhelper\tt.qc\t13;\"\tf\nhelper\tt.qc\t11;\"\tp\n\
         main\tt.qc\t12;\"\tf\nmain\tt.qc\t12;\"\tp\nl\tt.qc\t12;\"\tv\tfunction:main\n\n\
         a\tt.qc\t13;\"\tv\tfunction:helper\n\n"
    );
    let compiled = dump_build(SECOND, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Tags).unwrap(),
        "GAMMA\tt.qc\t9;\"\td\nBETA\tt.qc\t8;\"\td\nALPHA\tt.qc\t7;\"\td\nZETA\tt.qc\t11;\"\td\n\
         DELTA\tt.qc\t10;\"\td\nprecache_sound\tt.qc\t1;\"\tp\nprecache_sound2\tt.qc\t2;\"\tp\n\
         precache_model\tt.qc\t3;\"\tp\nsetmodel\tt.qc\t4;\"\tp\nself\tt.qc\t5;\"\tv\n\
         print\tt.qc\t6;\"\tp\nhidden\tt.qc\t12;\"\tv\x0cile:\n\n\
         dotranslate_a\tt.qc\t13;\"\tv\ndotranslate_b\tt.qc\t15;\"\tv\n\
         autocvar_c\tt.qc\t16;\"\tv\nmain\tt.qc\t18;\"\tf\nmain\tt.qc\t18;\"\tp\n\
         k\tt.qc\t19;\"\tv\tfunction:main\n\n_\tt.qc\t27;\"\tv\ndotranslate_1\tt.qc\t27;\"\tv\n"
    );
}

// spec FTEF-21.41: a definition is tagged at the token after its name and what is read with it,
// or after its `=`; a parameter at its function's body
#[test]
fn tags_lines_of_declarations_over_several_lines() {
    let source = "float arr[\n2];\nvoid(float a,\nfloat b)\nf2\n=\n\n{\n};\nfloat g2 =\n3;\n\
                  float f3(float x = 1,\nfloat y) = { return x; };\nenum { E1 };\nfloat g5;\n";
    let tags = dump(&dump_build(source, &["-Fdumptags"]), DumpFile::Tags).unwrap();
    // Read from the pinned FTEQCC's `.tags` of the same source.
    assert_eq!(
        tags,
        "arr\tt.qc\t2;\"\tv\nf2\tt.qc\t8;\"\tf\nf2\tt.qc\t8;\"\tp\n\
         a\tt.qc\t8;\"\tv\tfunction:f2\n\nb\tt.qc\t8;\"\tv\tfunction:f2\n\n\
         g2\tt.qc\t11;\"\tv\nf3\tt.qc\t13;\"\tf\nf3\tt.qc\t13;\"\tp\n\
         x\tt.qc\t13;\"\tv\tfunction:f3\n\ny\tt.qc\t13;\"\tv\tfunction:f3\n\n\
         E1\tt.qc\t14;\"\tv\ng5\tt.qc\t15;\"\tv\n"
    );
}

/// The macro lines of `SECOND`'s tags under the options `args`.
fn macro_tags(args: &[&str]) -> Vec<String> {
    let mut line = vec!["-Fdumptags"];
    line.extend_from_slice(args);
    let tags = dump(&dump_build(SECOND, &line), DumpFile::Tags).unwrap();
    tags.lines()
        .filter(|line| line.ends_with("\td"))
        .map(|line| line.split('\t').next().unwrap().to_owned())
        .collect()
}

// spec FTEF-21.41: the macros are walked by the table's buckets, `-max_macros` of them, and
// hashed in lower case under `caseinsens`
#[test]
fn macro_order_follows_the_table() {
    assert_eq!(macro_tags(&[]), ["GAMMA", "BETA", "ALPHA", "ZETA", "DELTA"]);
    assert_eq!(
        macro_tags(&["-max_macros", "100"]),
        ["GAMMA", "ZETA", "BETA", "DELTA", "ALPHA"]
    );
    assert_eq!(
        macro_tags(&["-Fcaseinsens"]),
        ["ALPHA", "DELTA", "GAMMA", "BETA", "ZETA"]
    );
}

// spec FTEF-21.41: `dumpopcodes` writes `enum qcop_e`, an opcode the target does not allow
// commented out, then `OP_NUMREALOPS`
#[test]
fn opcodes_as_the_oracle_writes_them() {
    let opcodes = dump(&dump_build(FIRST, &ALL), DumpFile::Opcodes).unwrap();
    assert!(opcodes.starts_with("enum qcop_e {\n\tOP_DONE = 0,\n\tOP_MUL_F = 1,\n"));
    assert!(opcodes.contains("\n\t// OP_MULSTORE_F = 66,\n"));
    assert!(opcodes.ends_with("\t// OP_CONV_FU64 = 281,\n\tOP_NUMREALOPS = 282\n};\n"));
    assert_eq!(opcodes.lines().count(), 285);
}

// spec FTEF-21.41: `dumpfilenames` prints each block's paths, `pakN` one less than the block,
// a used path in block 0, a sound's lowest block kept and a `*` path left out
#[test]
fn file_lists_as_the_oracle_prints_them() {
    let compiled = dump_build(SECOND, &ALL);
    assert_eq!(
        compiled.file_lists.as_deref(),
        Some("\nFile lists:\npak-1:\nu.mdl\n\npak0:\nb.wav\nc.wav\nm.mdl\n\n")
    );
}

/// Locals, temporaries, a branch, a loop, calls and each kind of immediate, for `annotate`.
const ANNOTATED: &str = "float x;
vector v;
string s;
void(float a) f;
float(float a, float b) g = { local float c; c = a * b + 2.5; if (c > 3) return c; v = '1 2 3'; s = \"a\\\"b\\n\"; f(c); while (c < 9) c = c + 1; return g(c, 0); };
void(float a) f = { x = a; };
void() main = { f(1); };
";

/// What the pinned FTEQCC prints of [`ANNOTATED`] under `-Tid -Fannotate`.
const ANNOTATED_CODE: &str = "code: t.qc:5: 1:MUL_F  a,  b,  temp_0;
code: t.qc:5: 1:ADD_F  temp_0,  2.5f,  c;
code: t.qc:5: 1:GT_F  c,  3f,  temp_0;
code: t.qc:5: 1:IFNOT  temp_0,  2;
code: t.qc:5: 1:RETURN  c;
code: t.qc:5: 1:STORE_V  '1 2 3',  v;
code: t.qc:5: 1:STORE_S  \"a\\\"b\\n\",  s;
code: t.qc:5: 1:STORE_F  c,  parm0;
code: t.qc:5: 1:CALL1  f;
code: t.qc:5: 1:LT_F  c,  9f,  temp_0;
code: t.qc:5: 1:IFNOT  temp_0,  3;
code: t.qc:5: 1:ADD_F  c,  1f,  c;
code: t.qc:5: 1:GOTO  -3;
code: t.qc:5: 1:STORE_F  c,  parm0;
code: t.qc:5: 1:STORE_F  0f,  parm1;
code: t.qc:5: 1:CALL2  g;
code: t.qc:5: 1:RETURN  return;
code: t.qc:5: 1:DONE;
code: t.qc:6: 1:STORE_F  a,  x;
code: t.qc:6: 1:DONE;
code: t.qc:7: 1:STORE_F  1f,  parm0;
code: t.qc:7: 1:CALL1  f;
code: t.qc:7: 1:DONE;
";

/// Integers, a field store through a pointer, a vector component; `annotate` turned on by a
/// pragma.
const PRAGMA_ANNOTATED: &str = "#pragma flag enable annotate
int i;
.float fl;
entity e;
void() a = { i = 7; i = -1; e.fl = 2; };
#message mid
void() b = { local vector q; q = '1 0 3'; q_y = 5; a(); };

void() c = { b(); };
";

/// What the pinned FTEQCC prints of [`PRAGMA_ANNOTATED`] under `-Tid`.
const PRAGMA_ANNOTATED_CODE: &str = "code: t.qc:5: 1:STORE_F  0x7i,  i;
code: t.qc:5: 1:STORE_F  0xffffffffi,  i;
code: t.qc:5: 1:FLDADDRESS  e,  fl,  temp_0;
code: t.qc:5: 1:STOREP_F  2f,  temp_0;
code: t.qc:5: 1:DONE;
code: t.qc:7: 1:STORE_V  '1 0 3',  q;
code: t.qc:7: 1:STORE_F  5f,  q_y;
code: t.qc:7: 1:CALL0  a;
code: t.qc:7: 1:DONE;
code: t.qc:9: 1:CALL0  b;
code: t.qc:9: 1:DONE;
";

// spec FTEF-21.47: each statement of each function, its opcode and the operands its row prints,
// locals and globals by name, the return value and parameters as `return` and `parmN`,
// temporaries as `temp_N`, immediates by their values, a jump by its offset
#[test]
fn annotate_prints_each_statement() {
    let compiled = dump_build(ANNOTATED, &["-Fannotate"]);
    assert_eq!(compiled.printed, ANNOTATED_CODE);
    assert_eq!(dump_build(ANNOTATED, &[]).printed, "");
}

// spec FTEF-21.47: the flag is read once every file is, so a pragma anywhere sets it for every
// function, and one turning it off after a function leaves that function unprinted
#[test]
fn annotate_is_read_at_the_end() {
    assert_eq!(
        dump_build(PRAGMA_ANNOTATED, &[]).printed,
        PRAGMA_ANNOTATED_CODE
    );
    let off = format!("{PRAGMA_ANNOTATED}#pragma flag disable annotate\n");
    assert_eq!(dump_build(&off, &[]).printed, "");
}

// spec FTEF-21.47: under `-Facc`, with no source file numbered, a line has no number
#[test]
fn annotate_numbers_the_source_file() {
    let compiled = dump_build(ANNOTATED, &["-Fannotate", "-Facc"]);
    assert!(
        compiled
            .printed
            .starts_with("code: t.qc:5: MUL_F  a,  b,  temp_0;\n"),
        "{}",
        compiled.printed
    );
}

// spec FTEF-21.29: under `nullemptystr` an empty string immediate is string offset 0, and an
// immediate of the text made before the flag keeps its offset
#[test]
fn nullemptystr_makes_empty_strings_null() {
    let out = fte_progs(
        "#pragma flag enable nullemptystr\nstring s;\nstring b = \"\";\n\
         void() main = { s = \"\"; s = b; };\n",
    );
    assert_eq!(words(&out, global(&out, "b"), 1), [0]);
    let main = body(&out, "main");
    assert_eq!(words(&out, main[0].a, 1), [0]);
    let before = fte_progs(
        "string s;\nvoid() main = { s = \"\"; };\n#pragma flag enable nullemptystr\n\
         void() m2 = { s = \"\"; };\n",
    );
    let first = body(&before, "main")[0];
    assert_ne!(words(&before, first.a, 1), [0]);
    assert_eq!(body(&before, "m2")[0], first);
}

// spec FTEF-21.30: under `brokenarray` an array named with no index is its first element, and
// an index still selects its element
#[test]
fn brokenarray_names_the_first_element() {
    let out = fte_progs(
        "#pragma flag enable brokenarray\nfloat a[3];\nfloat x;\n\
         void() main = { x = a; a = 5; x = a[1]; };\n",
    );
    let a = global(&out, "a[0]");
    let x = global(&out, "x");
    let main = body(&out, "main");
    // Read from the pinned FTEQCC's progs of the same source.
    assert_eq!(main[0], st(Opcode::StoreF, a, x, 0));
    assert_eq!(
        (main[1].b, words(&out, main[1].a, 1)),
        (a, vec![5.0f32.to_bits()])
    );
    assert_eq!(main[2], st(Opcode::StoreF, global(&out, "a[1]"), x, 0));
    let refused = tests::errors_fteqcc("float a[3];\nfloat x;\nvoid() main = { x = a; };\n");
    assert!(
        refused.iter().any(|m| m.contains("brokenarray")),
        "{refused:?}"
    );
}

// spec FTEF-21.31: a spawn function calls the class's own constructor first, then its
// parents'; under `rootconstructor` at the end of the last file the root's comes first
#[test]
fn rootconstructor_calls_the_root_first() {
    let classes = ".string classname;\nentity self;\nclass A { void() A = { }; };\n\
                   class B : A { void() B = { }; };\n";
    let calls = |out: &qc_progs::ProgsFile| {
        body(out, "spawnfunc_B")
            .iter()
            .filter(|s| s.op == u32::from(Opcode::Call0.number()))
            .map(|s| s.a)
            .collect::<Vec<_>>()
    };
    let plain = fte_progs(classes);
    let (a, b) = (global(&plain, "A::A"), global(&plain, "B::B"));
    assert_eq!(calls(&plain), [b, a]);
    let root = fte_progs(&format!("{classes}#pragma flag enable rootconstructor\n"));
    assert_eq!(calls(&root), [a, b]);
}

/// The opcodes of `main`'s statements in `source` under `lo`, without its `DONE`.
fn logic_ops(source: &str) -> Vec<u32> {
    let out = fte_progs(&format!(
        "#pragma flag enable lo\nfloat() f = #1;\nentity self;\n.float y;\nfloat x;\n\
         vector v;\nstring s;\nvoid() main = {{ {source} }};\n"
    ));
    let main = body(&out, "main");
    main.iter()
        .take(main.len().saturating_sub(1))
        .map(|s| s.op)
        .collect()
}

// spec FTEF-21.32: under `lo` the left operand of `&&` is tested by `IFNOT` and of `||` by
// `IF` before the right one is read, the jump landing on the operator; a jump to the next
// statement, or past one statement with no side effect, is dropped; a constant true left
// operand is not tested; a vector is its dot product with itself; an operator that folds drops
// every statement from the jump on
#[test]
fn logicops_test_the_left_operand_first() {
    let op = |op: Opcode| u32::from(op.number());
    let out = fte_progs(
        "#pragma flag enable lo\nfloat() f = #1;\nfloat x;\nvoid() main = { x = (x || f()); };\n",
    );
    let main = body(&out, "main");
    let x = global(&out, "x");
    // Read from the pinned FTEQCC's progs of the same sources.
    assert_eq!(main[0], st(Opcode::If, x, 2, 0));
    assert_eq!(main[1].op, op(Opcode::Call0));
    assert_eq!(main[2], st(Opcode::Or, x, 1, x));
    assert_eq!(
        logic_ops("x = (!x && f());"),
        [
            op(Opcode::NotF),
            op(Opcode::IfNot),
            op(Opcode::Call0),
            op(Opcode::And)
        ]
    );
    assert_eq!(
        logic_ops("x = (f() && y);"),
        [op(Opcode::Call0), op(Opcode::StoreF), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && self.y);"),
        [op(Opcode::LoadF), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (v && f());"),
        [
            op(Opcode::MulV),
            op(Opcode::IfNot),
            op(Opcode::Call0),
            op(Opcode::And)
        ]
    );
    assert_eq!(
        logic_ops("x = (1 && f());"),
        [op(Opcode::Call0), op(Opcode::And)]
    );
    assert_eq!(logic_ops("x = (0 && f());"), [op(Opcode::StoreF)]);
    assert_eq!(
        logic_ops("x = (s && f());"),
        [op(Opcode::IfNot), op(Opcode::Call0), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && v);"),
        [op(Opcode::MulV), op(Opcode::And)]
    );
    // One statement that writes a global, by operand b or c, is a side effect and keeps its jump.
    assert_eq!(
        logic_ops("x = (x && (self.y = x));"),
        [
            op(Opcode::IfNot),
            op(Opcode::Address),
            op(Opcode::StorepF),
            op(Opcode::And)
        ]
    );
    assert_eq!(
        logic_ops("x = (x && (s = \"a\"));"),
        [op(Opcode::IfNot), op(Opcode::StoreS), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && (x = x * 2));"),
        [op(Opcode::IfNot), op(Opcode::MulF), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && (x * 2));"),
        [op(Opcode::MulF), op(Opcode::And)]
    );
}

// spec FTEF-21.32: on the FTE target one statement that writes a global by operand b or c is a
// side effect and keeps its jump, and a field store, which reads c, is none
#[test]
fn logicops_side_effects_on_the_fte_target() {
    use qc_progs::Op::{
        AndF, AndFi, BitorF, BitsetstorepF, ConvItof, IfnotF, MulstorepF, StoreI, StorefF, StorepF,
    };
    let ops = |source: &str| -> Vec<u32> {
        let out = fte_progs(&format!(
            "#pragma target fte\n#pragma flag enable lo\nentity self;\n.float y;\nfloat x;\n\
             int i;\nfloat *p;\nvoid() main = {{ {source} }};\n"
        ));
        let main = body(&out, "main");
        main.iter()
            .take(main.len().saturating_sub(1))
            .map(|s| s.op)
            .collect()
    };
    let numbers = |ops: &[qc_progs::Op]| -> Vec<u32> {
        ops.iter()
            .map(|op| u32::try_from(op.number()).unwrap())
            .collect()
    };
    // Read from the pinned FTEQCC's progs of the same sources.
    assert_eq!(
        ops("x = (x && (i = 2));"),
        numbers(&[IfnotF, StoreI, AndFi, ConvItof])
    );
    assert_eq!(
        ops("x = (x && (x |= 4));"),
        numbers(&[IfnotF, BitorF, AndF])
    );
    assert_eq!(
        ops("x = (x && (*p = 2));"),
        numbers(&[IfnotF, StorepF, AndF])
    );
    assert_eq!(
        ops("x = (x && (*p |= 4));"),
        numbers(&[IfnotF, BitsetstorepF, AndF])
    );
    assert_eq!(
        ops("x = (x && (*p *= 2));"),
        numbers(&[IfnotF, MulstorepF, AndF])
    );
    assert_eq!(ops("x = (x && (self.y = 2));"), numbers(&[StorefF, AndF]));
}

// spec FTEF-21.33: under `reciprocal-math` a division by a constant float is a multiplication by
// its reciprocal, computed as a double, and a constant of exponent 0 is still divided by
#[test]
fn reciprocal_math_multiplies_by_the_reciprocal() {
    let out = fte_progs(
        "#pragma flag enable reciprocal-math\nfloat x;\nvector v;\n\
         void() main = { x = x / 4; x = x / 3; v = v / 2; x = x / 0; };\n",
    );
    let main = body(&out, "main");
    let (x, v) = (global(&out, "x"), global(&out, "v"));
    // Read from the pinned FTEQCC's progs of the same source, but the last.
    assert_eq!(
        (main[0].op, main[0].a, main[0].c),
        (u32::from(Opcode::MulF.number()), x, x)
    );
    assert_eq!(words(&out, main[0].b, 1), [1_048_576_000]);
    assert_eq!(words(&out, main[1].b, 1), [1_051_372_203]);
    assert_eq!(
        (main[2].op, main[2].a, main[2].c),
        (u32::from(Opcode::MulVf.number()), v, v)
    );
    assert_eq!(words(&out, main[2].b, 1), [1_056_964_608]);
    assert_eq!(main[3].op, u32::from(Opcode::DivF.number()));
    let plain = fte_progs("float x;\nvoid() main = { x = x / 4; };\n");
    assert_eq!(body(&plain, "main")[0].op, u32::from(Opcode::DivF.number()));
}

// spec FTEF-21.33: on a target with `OP_DIV_VF` and `OP_DIV_IF`, `reciprocal-math` makes each
// a multiplication by the reciprocal
#[test]
fn reciprocal_math_multiplies_a_vector_and_an_int() {
    let out = fte_progs(
        "#pragma target fte\n#pragma flag enable reciprocal-math\nfloat x;\nvector v;\nint i;\n\
         void() main = { v = v / 2; x = i / 4.0; };\n",
    );
    let main = body(&out, "main");
    // Read from the pinned FTEQCC's progs of the same source: `MUL_VF` by 0.5, `MUL_IF` by 0.25.
    assert_eq!(main[0].op, u32::from(Opcode::MulVf.number()));
    assert_eq!(words(&out, main[0].b, 1), [1_056_964_608]);
    let mul_if = u32::try_from(qc_progs::Op::MulIf.number()).unwrap();
    assert_eq!(main[1].op, mul_if);
    assert_eq!(words(&out, main[1].b, 1), [1_048_576_000]);
}

// spec FTEF-21.34: under `allowuninit` where a body ends its parameters and locals share the
// words after the private blocks with every other such body's, the globals ending after the
// longest, and have no definitions; the address of a local keeps the block private
#[test]
fn allowuninit_overlaps_the_locals() {
    let source = "float x;\nvoid(float p) a = { local float l, m; l = p; m = l; x = m; };\n\
                  void() b = { local float q; q = x; x = q; };\n\
                  void() c = { local float r = 5; x = r; };\n";
    let parm_starts = |out: &qc_progs::ProgsFile| {
        out.functions
            .iter()
            .skip(1)
            .map(|f| f.parm_start)
            .collect::<Vec<_>>()
    };
    let private = fte_progs(source);
    let shared = fte_progs(&format!("#pragma flag enable allowuninit\n{source}"));
    // Read from the pinned FTEQCC's progs of the same sources: 30, 33 and 34, then 30 for all.
    let first = parm_starts(&private)[0];
    assert_eq!(parm_starts(&private), [first, first + 3, first + 4]);
    assert_eq!(parm_starts(&shared), [first, first, first]);
    assert_eq!(shared.globals.len(), private.globals.len() - 2);
    let names = |out: &qc_progs::ProgsFile| {
        out.global_defs
            .iter()
            .map(|d| tests::string(out, d.s_name))
            .collect::<Vec<_>>()
    };
    assert!(names(&private).iter().any(|n| n == "q"));
    assert!(
        !names(&shared)
            .iter()
            .any(|n| ["p", "l", "m", "q", "r"].contains(&n.as_str()))
    );
    let addressed = fte_progs(
        "#pragma flag enable allowuninit\n#pragma target fte\nfloat x;\nfloat *ptr;\n\
         void() a = { local float l; ptr = &l; };\nvoid() b = { local float q; q = x; };\n",
    );
    let starts = parm_starts(&addressed);
    assert_eq!(starts[1], starts[0] + 1);
}

// spec FTEF-21.35: under `fastarrays` a setter of more than six slots first stores through a
// pointer where the engine sets `__ext__fasttrackarrays`, a global made before its parameters;
// with `boundchecks` off neither array function tests the index
#[test]
fn fastarrays_store_through_a_pointer() {
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let out = fte_progs(
        "#pragma flag enable fastarrays\nfloat a[8];\nfloat i;\nvoid() main = { a[i] = 5; };\n",
    );
    let set = body(&out, "ArraySet*a");
    let (fast, index, value) = (
        global(&out, "__ext__fasttrackarrays"),
        global(&out, "indexs___"),
        global(&out, "value___"),
    );
    // Read from the pinned FTEQCC's progs of the same sources.
    assert_eq!(fast, global(&out, "ArraySet*a") + 1);
    let prologue: Vec<_> = set.iter().take(6).map(|s| (s.op, s.a, s.b, s.c)).collect();
    assert_eq!(
        prologue,
        [
            (number(qc_progs::Op::IfnotI), fast, 6, 0),
            (number(qc_progs::Op::ConvFtoi), index, 0, index),
            (number(qc_progs::Op::Boundcheck), index, 8, 0),
            (
                number(qc_progs::Op::Globaladdress),
                global(&out, "a"),
                index,
                index
            ),
            (number(qc_progs::Op::StorepF), value, index, 0),
            (number(qc_progs::Op::Return), value, 0, 0),
        ]
    );
    assert_eq!(set[6].op, u32::from(Opcode::Lt.number()));
    assert_eq!(set[7].op, u32::from(Opcode::If.number()));
    let vectors = fte_progs(
        "#pragma flag enable fastarrays\n#pragma flag disable boundchecks\nvector a[7];\n\
         float i;\nvector w;\nvoid() main = { a[i] = '1 2 3'; w = a[i]; };\n",
    );
    let set = body(&vectors, "ArraySet*a");
    let ops: Vec<_> = set.iter().take(8).map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            number(qc_progs::Op::IfnotI),
            number(qc_progs::Op::ConvFtoi),
            number(qc_progs::Op::MulI),
            number(qc_progs::Op::Globaladdress),
            number(qc_progs::Op::StorepV),
            number(qc_progs::Op::Return),
            u32::from(Opcode::Lt.number()),
            u32::from(Opcode::IfNot.number()),
        ]
    );
    let get = body(&vectors, "ArrayGet*a");
    assert_eq!(get[0].op, u32::from(Opcode::Lt.number()));
    assert_eq!(get[1].op, u32::from(Opcode::IfNot.number()));
    let small = fte_progs(
        "#pragma flag enable fastarrays\nfloat a[6];\nfloat i;\nvoid() main = { a[i] = 5; };\n",
    );
    assert_eq!(
        body(&small, "ArraySet*a")[0].op,
        u32::from(Opcode::Lt.number())
    );
}

// spec FTEF-21.36: under a target with `pointerrelocs` an address at global scope, or of an
// array's element, is a global whose word is the byte address with the top bit set, relocated
// by the definition's offset; a definition's first word has one such immediate
#[test]
fn pointerrelocs_relocate_addresses() {
    let out = fte_progs(
        "#pragma target fte_6614\nfloat x; float y[3];\nfloat *p = &x; float *r = &y[2];\n\
         void() main = { local float *q; q = &y[1]; *q = 3; q = &x; q = &y[1]; q = &y[0]; \
         q = &y[0]; q = &y; };\n",
    );
    let address = |def: i32| (u32::try_from(def).unwrap() * 4) | (1 << 31);
    let store_p = u32::try_from(qc_progs::Op::StoreP.number()).unwrap();
    let (x, y) = (global(&out, "x"), global(&out, "y[0]"));
    assert_eq!(words(&out, global(&out, "p"), 1), [address(x)]);
    assert_eq!(words(&out, global(&out, "r"), 1), [address(y + 2)]);
    // Read from the pinned FTEQCC's progs of the same source: the address is an immediate,
    // stored with `STORE_P`, made again for each but an offset of 0, and `&x` and `&y` are
    // `GLOBALADDRESS`.
    let main = body(&out, "main");
    let q = global(&out, "q");
    let globaladdress = u32::try_from(qc_progs::Op::Globaladdress.number()).unwrap();
    let ops: Vec<_> = main.iter().map(|s| s.op).collect();
    assert_eq!(
        ops[..7],
        [
            store_p,
            u32::from(Opcode::StorepF.number()),
            globaladdress,
            store_p,
            store_p,
            store_p,
            globaladdress
        ]
    );
    assert_eq!(main[0].b, q);
    assert_eq!(words(&out, main[0].a, 1), [address(y + 1)]);
    assert_ne!(main[3].a, main[0].a);
    assert_eq!(words(&out, main[3].a, 1), [address(y + 1)]);
    assert_eq!(words(&out, main[4].a, 1), [address(y)]);
    assert_eq!(main[5].a, main[4].a);
}

// spec FTEF-21.37: a float past the parameters of a function type read with `qcfuncs` off and
// `assumedouble` on is converted to a double, and one of a type read without them is not
#[test]
fn vargtodouble_converts_variadic_floats() {
    let source = "#pragma target fte\n#pragma flag disable qcfuncs\n\
                  #pragma flag enable assumedouble\nvoid pf(string s, ...) = #1;\nfloat f;\n\
                  void main() { pf(\"x\", f); }\n";
    let conv = u32::try_from(qc_progs::Op::ConvFd.number()).unwrap();
    let call = u32::try_from(qc_progs::Op::Call2h.number()).unwrap();
    // Read from the pinned FTEQCC's progs of the same source.
    let out = fte_progs(source);
    let main = body(&out, "main");
    let f = global(&out, "f");
    let at = main.iter().position(|s| s.op == call).unwrap();
    let (converted, called) = (main[at - 1], main[at]);
    assert_eq!((converted.op, converted.a), (conv, f));
    assert_eq!(called.c, converted.c);
    let floats = fte_progs(&source.replace("#pragma flag enable assumedouble\n", ""));
    let main = body(&floats, "main");
    let called = main.iter().find(|s| s.op == call).unwrap();
    assert_eq!(called.c, global(&floats, "f"));
}

// spec FTEF-21.37: a field read past the parameters is loaded where it is read and converted to
// a double there, before a later argument's call
#[test]
fn vargtodouble_loads_a_field_where_it_is_read() {
    let source = "#pragma target fte\n#pragma flag disable qcfuncs\n\
                  #pragma flag enable assumedouble\nvoid pf(string s, ...) = #1;\nentity self;\n\
                  .float a, b;\nfloat() g = { return 1; };\n\
                  void main() { pf(\"x\", self.a, g(), self.b); }\n";
    let out = fte_progs(source);
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let ops: Vec<u32> = body(&out, "main")
        .iter()
        .map(|s| s.op)
        .filter(|&op| op != number(qc_progs::Op::StoreV))
        .collect();
    // Read from the pinned FTEQCC's progs of the same source.
    let (load, conv) = (number(qc_progs::Op::LoadF), number(qc_progs::Op::ConvFd));
    assert_eq!(
        ops,
        [
            load,
            conv,
            number(qc_progs::Op::Call0),
            conv,
            load,
            conv,
            number(qc_progs::Op::StoreI64),
            number(qc_progs::Op::StoreI64),
            number(qc_progs::Op::Call4h),
            number(qc_progs::Op::Done),
        ]
    );
}

// spec FTEF-21.38: under `assumeint` `&&` or `||` of two constants of a float and an integer
// folds to an integer, so a vector multiplied by it is `MUL_IV`; without it, to a float
#[test]
fn assumeint_folds_logic_to_integers() {
    let source = "#pragma target fte\n#pragma flag enable assumeint\nvector v;\n\
                  void() main = { v = (1.5 && 2) * v; v = (2 || 1.5) * v; };\n";
    let mul_iv = u32::try_from(qc_progs::Op::MulIv.number()).unwrap();
    // Read from the pinned FTEQCC's progs of the same source.
    let out = fte_progs(source);
    let main = body(&out, "main");
    assert_eq!((main[0].op, main[1].op), (mul_iv, mul_iv));
    assert_eq!(words(&out, main[0].a, 1), [1]);
    let floats =
        fte_progs("#pragma target fte\nvector v;\nvoid() main = { v = (1.5 && 2i) * v; };\n");
    assert_eq!(
        body(&floats, "main")[0].op,
        u32::from(Opcode::MulFv.number())
    );
}

// spec FTEF-21.39: under `omitinternals` a global has no record unless it is a function, a
// field, an initialised string, an `autocvar_` global or `__used`
#[test]
fn omitinternals_drops_internal_records() {
    let source = "entity self, world;\nfloat x; float autocvar_foo; string s = \"hi\"; string e;\n\
                  __used float kept; .float fl; vector v; float arr[2];\nconst float c = 3;\n\
                  void() main = { local float l; l = x + c + kept + arr[1] + autocvar_foo; \
                  s = e; v = v * 2; self = world; self.fl = 1; static .float sf; self.sf = 2; };\n";
    let names = |out: &qc_progs::ProgsFile| -> Vec<String> {
        out.global_defs
            .iter()
            .map(|d| tests::string(out, d.s_name))
            .collect()
    };
    let omitted = names(&fte_progs(&format!(
        "#pragma flag enable omitinternals\n{source}"
    )));
    // Read from the pinned FTEQCC's progs of the same source; its own stripping of what no
    // statement reads (`QCC_DetermineNeededSymbols`) is not modelled.
    for kept in ["autocvar_foo", "s", "kept", "fl", "main"] {
        assert!(omitted.iter().any(|n| n == kept), "{kept} in {omitted:?}");
    }
    // A static `.float` in a body is a variable of a field, no constant: no field record.
    for dropped in [
        "self", "world", "x", "e", "v", "arr[0]", "arr[1]", "c", "l", "sf",
    ] {
        assert!(
            !omitted.iter().any(|n| n == dropped),
            "{dropped} in {omitted:?}"
        );
    }
    let out = fte_progs(source);
    let all = names(&out);
    for name in ["self", "x", "e", "v", "arr[1]", "c", "l", "sf"] {
        assert!(all.iter().any(|n| n == name), "{name} in {all:?}");
    }
    let fields: Vec<String> = out
        .field_defs
        .iter()
        .map(|d| tests::string(&out, d.s_name))
        .collect();
    assert!(!fields.iter().any(|n| n == "sf"), "{fields:?}");
}

// spec FTEF-21.7: with `qcfuncs` off a body's parameters are the list before its name
#[test]
fn a_body_takes_the_list_before_its_name() {
    let out = fte_progs(
        "#pragma flag disable qcfuncs\nfloat(float x, float y) g = { return x - y; };\n\
         float() h = { return g(5, 2); };\n",
    );
    let g = &out.functions[1];
    assert_eq!((g.numparms, g.parm_size[..2].to_vec()), (2, vec![1, 1]));
    // Read from the pinned FTEQCC's progs of the same source: `SUB_F x y`, then `RETURN`.
    let main = body(&out, "g");
    let (x, y) = (global(&out, "x"), global(&out, "y"));
    assert_eq!(
        (main[0].op, main[0].a, main[0].b),
        (u32::from(Opcode::SubF.number()), x, y)
    );
    assert_eq!(main[1].op, u32::from(Opcode::Return.number()));
}

// spec FTEF-21.28: a null is returned as the zero vector from a function of a vector and as
// the float 0 from any other
#[test]
fn a_returned_null_is_a_zero_of_the_return_type() {
    for target in ["#pragma target fte\n", ""] {
        let p = fte_progs(&format!(
            "{target}float x;\nvector() rv = {{ if (x) return 0; return __NULL__; }};\n\
             entity() re = {{ return 0; }};\nstring() rs = {{ return __NULL__; }};\n\
             void() use = {{ rv(); re(); rs(); }};\n"
        ));
        let returns = |name: &str| -> Vec<i32> {
            body(&p, name)
                .into_iter()
                .filter(|s| s.op == u32::from(Opcode::Return.number()))
                .map(|s| s.a)
                .collect()
        };
        let vector = immediate_vector(&p, [0.0; 3]);
        assert_eq!(returns("rv"), [vector, vector], "{target}");
        let float = immediate(&p, 0.0);
        assert_eq!(returns("re"), [float], "{target}");
        assert_eq!(returns("rs"), [float], "{target}");
    }
}

/// The names and bytes of the zip `compiled` writes after its progs, in its order.
fn zipped(compiled: &Compiled) -> Vec<(String, Vec<u8>)> {
    let mut out = bytes(&compiled.progs);
    compiled.embedded.append_to(&mut out).unwrap();
    let mut zip = Zip::open(Cursor::new(out)).unwrap();
    let names: Vec<String> = zip.names().map(str::to_owned).collect();
    let mut files = Vec::with_capacity(names.len());
    for name in names {
        let data = zip.read(&name).unwrap().unwrap();
        files.push((name, data));
    }
    files
}

/// `top.qc`, which includes `inc.qh`, built with the module's source `progs.src`.
fn with_sources(top: &str) -> Compiled {
    let mut db = Db::new();
    db.set_dialect(qc_sema::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("top.qc"),
        top.as_bytes().to_vec(),
    );
    db.set_file(
        FileId::new(1),
        PathBuf::from("inc.qh"),
        b"float\0x;\n".to_vec(),
    );
    let mut input = ModuleInput {
        compiled: vec![FileId::new(0)],
        source: Some(BuildFile {
            name: b"progs.src".to_vec(),
            bytes: b"progs.dat\ntop.qc".to_vec(),
        }),
        ..ModuleInput::default()
    };
    input
        .build_files
        .insert(PathBuf::from("d.txt"), b"data".to_vec());
    compile_module(&mut db, &input, |_| "top.qc".to_owned()).unwrap()
}

// spec FTEF-21.40: with `embedsrc` on at the end of the compile, the zip holds the source files
// `QCC_LoadFile` read, the last first, among the data files: the module's source, each compiled
// file and each file it includes, by the name it was read by, each NUL a space and without the
// line feed the loader writes after it
#[test]
fn embedsrc_writes_the_source_files() {
    let top = "#include \"inc.qh\"\n#datafile \"d.txt\" x\n#pragma flag enable embedsrc\n";
    let compiled = with_sources(top);
    let listed: Vec<(String, Vec<u8>)> = vec![
        ("d.txt".to_owned(), b"data".to_vec()),
        ("inc.qh".to_owned(), b"float x;\n".to_vec()),
        ("top.qc".to_owned(), top.as_bytes().to_vec()),
        ("progs.src".to_owned(), b"progs.dat\ntop.qc".to_vec()),
    ];
    assert_eq!(zipped(&compiled), listed);
}

// spec FTEF-21.40: with `embedsrc` off, the zip holds the data files alone; a flag turned off
// before the end of the compile writes none
#[test]
fn source_files_need_embedsrc_at_the_end() {
    let data = vec![("d.txt".to_owned(), b"data".to_vec())];
    let off = with_sources("#include \"inc.qh\"\n#datafile \"d.txt\" x\n");
    assert_eq!(zipped(&off), data);
    let toggled = with_sources(
        "#pragma flag enable embedsrc\n#include \"inc.qh\"\n#datafile \"d.txt\" x\n\
         #pragma flag disable embedsrc\n",
    );
    assert_eq!(zipped(&toggled), data);
}

// spec FTEF-21.40: the `ftedebug` target the compile ends at writes the source files as
// `embedsrc` does; one left before the end writes none
#[test]
fn the_debug_target_writes_the_source_files() {
    let names = |top: &str| -> Vec<String> {
        zipped(&with_sources(top))
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    let debug = names("#include \"inc.qh\"\n#pragma target ftedebug\n");
    assert_eq!(debug, ["inc.qh", "top.qc", "progs.src"]);
    let left = names("#pragma target ftedebug\n#include \"inc.qh\"\n#pragma target fte\n");
    assert_eq!(left, Vec::<String>::new());
}

// spec FTEF-21.29: a parameter's default is the immediate its own file's flags make: an empty
// string written where `nullemptystr` is off keeps its text, though the file whose call passes
// it turned the flag on (FTE-18.7)
#[test]
fn a_default_is_made_with_its_own_files_flags() {
    let out = tests::fte_files(&[
        ("a.qc", "void(string s = \"\") f = {};\n"),
        (
            "b.qc",
            "#pragma flag enable nullemptystr\nvoid() main = { f(); };\n",
        ),
    ]);
    let main = body(&out, "main");
    let stored = main
        .iter()
        .find(|s| s.b == i32::from(PROGS_OFS_PARM0))
        .unwrap();
    assert_ne!(words(&out, stored.a, 1), [0]);
}

// spec FTEF-21.29: with autoprototyping, a default of a function declared in a later file is
// made with that file's flags, though the call that passes it is compiled first (FTE-18.7)
#[test]
fn a_default_declared_later_is_made_with_its_own_files_flags() {
    let out = tests::fte_files(&[
        (
            "a.qc",
            "#pragma autoproto\n#pragma flag enable nullemptystr\nvoid() main = { f(); };\n",
        ),
        (
            "b.qc",
            "#pragma flag disable nullemptystr\nvoid(string s = \"\") f = {};\n",
        ),
    ]);
    let main = body(&out, "main");
    let stored = main
        .iter()
        .find(|s| s.b == i32::from(PROGS_OFS_PARM0))
        .unwrap();
    assert_ne!(words(&out, stored.a, 1), [0]);
}

// spec FTEF-21.48: an alias is a definition of its own name at the words of what it names, a
// vector alias's components at the target's words
#[test]
fn an_alias_is_a_definition_at_its_targets_words() {
    let p = fte_progs(
        "#pragma flag enable attributes\nfloat a; vector v;\n\
         [[alias(\"a\")]] float b;\n\
         [[alias(\"v\")]] vector w;\n\
         void() main = { b = 1; w_y = 2; };\n",
    );
    let (a, v) = (global(&p, "a"), global(&p, "v"));
    assert_eq!(global(&p, "b"), a);
    assert_eq!(global(&p, "w"), v);
    assert_eq!(global(&p, "w_y"), v + 1);
    let main = body(&p, "main");
    assert_eq!((main[0].b, main[1].b), (a, v + 1), "{main:?}");
}
