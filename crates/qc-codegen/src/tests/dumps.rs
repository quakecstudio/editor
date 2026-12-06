// SPDX-License-Identifier: GPL-3.0-or-later

//! The files FTEQCC's dump flags write beside the output and the file lists `dumpfilenames`
//! prints (FTEF-21.41), the global an intrinsic no definition names is (FTEF-17.22), and what
//! `annotate` prints of each function (FTEF-21.47). Each
//! expected text was read from the pinned FTEQCC (`fteqcc -Tid` with the same flags) compiling
//! the same `t.qc`; it writes no `.cfg` (its `QCC_DumpAutoCvars` never closes the file), so that
//! dump's text is the one its format strings give.

use std::path::{Path, PathBuf};

use qc_preproc::CommandLine;
use qc_sema::{Db, FileId, ModuleInput};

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

/// `t.qc`, `source`, compiled under the FTEQCC profile for the id target with `args`.
fn build(source: &str, args: &[&str]) -> Compiled {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let mut line = vec!["-Tid"];
    line.extend_from_slice(args);
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new(&line),
        ..ModuleInput::default()
    };
    compile_module(&mut db, &input, |_| "t.qc".to_owned()).unwrap()
}

/// The text of the dump `file` of `compiled`, `None` when it was not written.
fn dump(compiled: &Compiled, file: DumpFile) -> Option<String> {
    compiled
        .dumps
        .iter()
        .find(|dump| dump.file == file)
        .map(|dump| String::from_utf8(dump.bytes.clone()).unwrap())
}

// spec FTEF-21.41: with no dump flag nothing is written beside the output and nothing printed
#[test]
fn no_flag_writes_no_dump() {
    let compiled = build(FIRST, &[]);
    assert!(compiled.dumps.is_empty());
    assert_eq!(compiled.file_lists, None);
}

// spec FTEF-21.41: each file is the output's name, a `.` and the dump's suffix, written in
// `QCC_WriteData`'s order
#[test]
fn dumps_are_named_after_the_output_in_order() {
    let compiled = build(FIRST, &ALL);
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
    let compiled = build(&format!("{FIRST}#pragma flag enable dumpfields\n"), &[]);
    assert!(dump(&compiled, DumpFile::Fields).is_some());
    assert!(dump(&compiled, DumpFile::Symbols).is_none());
}

// spec FTEF-21.41: `dumpfields` writes each field record's offset, basic type and name
#[test]
fn fields_as_the_oracle_writes_them() {
    let compiled = build(FIRST, &ALL);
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
    let compiled = build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Symbols).unwrap(),
        "data           4 precache_sound\ndata           4 health\ndata          12 origin\n\
         data           4 autocvar_sv_x\ndata           4 autocvar_name\ndata          12 \
         autocvar_v\nbss            4 g\ndata           4 dotranslate_hi\ndata           4 \
         helper\ndata           4 main\n"
    );
    let compiled = build(SECOND, &ALL);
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
    let compiled = build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::AutoCvars).unwrap(),
        "set sv_x\t3\t//a cvar\nset name\t\"bob\"\nset v\t\"1 2 3\"\nset v_x\t1\nset v_y\t2\n\
         set v_z\t3\n"
    );
    let compiled = build(SECOND, &ALL);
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
    let compiled = build(source, &["-Fdumpautocvars"]);
    assert_eq!(
        dump(&compiled, DumpFile::AutoCvars).unwrap(),
        "//set e\t ?\nset speed\t5\t//how fast\n"
    );
    assert_eq!(
        build(source, &["-Fdumpsymbols"]).dumps[0].bytes,
        b"bss            4 autocvar_e\ndata           4 main\nbss            4 autocvar\n\
          data           4 autocvar_speed\n"
    );
}

// spec FTEF-21.41: `dumplocalisation` writes each `dotranslate_` string as a gettext entry: its
// comment, where it was made, its text escaped and split after each line feed
#[test]
fn localisation_as_the_oracle_writes_it() {
    let compiled = build(FIRST, &ALL);
    assert_eq!(
        dump(&compiled, DumpFile::Localisation).unwrap(),
        "#: t.qc:8\nmsgid \"hello\\n\"\n\"\\\"there\\\"\"\nmsgstr \"\"\n\n"
    );
    let compiled = build(SECOND, &ALL);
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
    let compiled = build(FIRST, &ALL);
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
    let compiled = build(SECOND, &ALL);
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
    let tags = dump(&build(source, &["-Fdumptags"]), DumpFile::Tags).unwrap();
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
    let tags = dump(&build(SECOND, &line), DumpFile::Tags).unwrap();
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
    let opcodes = dump(&build(FIRST, &ALL), DumpFile::Opcodes).unwrap();
    assert!(opcodes.starts_with("enum qcop_e {\n\tOP_DONE = 0,\n\tOP_MUL_F = 1,\n"));
    assert!(opcodes.contains("\n\t// OP_MULSTORE_F = 66,\n"));
    assert!(opcodes.ends_with("\t// OP_CONV_FU64 = 281,\n\tOP_NUMREALOPS = 282\n};\n"));
    assert_eq!(opcodes.lines().count(), 285);
}

// spec FTEF-21.41: `dumpfilenames` prints each block's paths, `pakN` one less than the block,
// a used path in block 0, a sound's lowest block kept and a `*` path left out
#[test]
fn file_lists_as_the_oracle_prints_them() {
    let compiled = build(SECOND, &ALL);
    assert_eq!(
        compiled.file_lists.as_deref(),
        Some("\nFile lists:\npak-1:\nu.mdl\n\npak0:\nb.wav\nc.wav\nm.mdl\n\n")
    );
}

// spec FTEF-17.22: an intrinsic no definition names is a global function of its name, made where
// it is read, which a target with no `OP_RAND0` calls
#[test]
fn an_undeclared_intrinsic_is_a_global() {
    let source = "void() main = { local float f; f = random(); local vector v; v = randomv(); };\n";
    let compiled = build(source, &["-Fdumpsymbols", "-Fdumptags"]);
    assert_eq!(
        dump(&compiled, DumpFile::Symbols).unwrap(),
        "data           4 main\nbss            4 random\nbss            4 randomv\n"
    );
    assert_eq!(
        dump(&compiled, DumpFile::Tags).unwrap(),
        "main\tt.qc\t1;\"\tf\nmain\tt.qc\t1;\"\tp\nf\tt.qc\t1;\"\tv\tfunction:main\n\n\
         random\tt.qc\t1;\"\tv\nv\tt.qc\t1;\"\tv\tfunction:main\n\nv_x\tt.qc\t1;\"\tv\t\
         function:main\n\nv_y\tt.qc\t1;\"\tv\tfunction:main\n\nv_z\tt.qc\t1;\"\tv\t\
         function:main\n\nrandomv\tt.qc\t1;\"\tv\n"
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
    let compiled = build(ANNOTATED, &["-Fannotate"]);
    assert_eq!(compiled.printed, ANNOTATED_CODE);
    assert_eq!(build(ANNOTATED, &[]).printed, "");
}

// spec FTEF-21.47: the flag is read once every file is, so a pragma anywhere sets it for every
// function, and one turning it off after a function leaves that function unprinted
#[test]
fn annotate_is_read_at_the_end() {
    assert_eq!(build(PRAGMA_ANNOTATED, &[]).printed, PRAGMA_ANNOTATED_CODE);
    let off = format!("{PRAGMA_ANNOTATED}#pragma flag disable annotate\n");
    assert_eq!(build(&off, &[]).printed, "");
}

// spec FTEF-21.47: under `-Facc`, with no source file numbered, a line has no number
#[test]
fn annotate_numbers_the_source_file() {
    let compiled = build(ANNOTATED, &["-Fannotate", "-Facc"]);
    assert!(
        compiled
            .printed
            .starts_with("code: t.qc:5: MUL_F  a,  b,  temp_0;\n"),
        "{}",
        compiled.printed
    );
}
