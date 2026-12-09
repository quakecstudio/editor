// SPDX-License-Identifier: GPL-3.0-or-later

//! The GMQCC oracle (L-90): graphitemaster/gmqcc at the commit `oracles/gmqcc.toml` pins,
//! fetched as GitHub's archive of that commit and checked by the SHA-256 of the files inside
//! it, then built unchanged with the system C++ compiler: `gmqcc`, the compiler, and `qcvm`, its
//! standalone VM. `cargo xtask oracles gmqcc` builds them and runs the GMQCC tests differential:
//! each program of the archive's `tests/` whose template runs it with `-execute` is compiled by
//! GMQCC and by qc-codegen, as `test.cpp` compiles it, and run by `qcvm` with the template's
//! arguments; the two must print the same, unless `oracles/gmqcc/divergences.toml` lists the
//! test with the spec statement that says why. Nothing of GMQCC is committed (LIC-7); its MIT
//! notice is `crates/qc-codegen/LICENSE-gmqcc.txt`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use qc_codegen::compile_module;
use qc_preproc::CommandLine;
use qc_sema::{Db, Dialect, FileId, ModuleInput};
use serde::Deserialize;

use super::compile::Compiler;
use super::maps::{Archive, fetch_archive, unpack};
use super::{OUT, codegen, sha256};
use crate::download::Net;
use crate::exec::Exec;

/// The pin, relative to the repository root.
const PINS: &str = "oracles/gmqcc.toml";
/// The tests whose output is known to differ, relative to the repository root.
const DIVERGENCES: &str = "oracles/gmqcc/divergences.toml";
/// The compiler's files, `GSRCS` of GMQCC's `Makefile`.
const GMQCC_FILES: [&str; 14] = [
    "ast.cpp",
    "code.cpp",
    "conout.cpp",
    "fold.cpp",
    "ftepp.cpp",
    "intrin.cpp",
    "ir.cpp",
    "lexer.cpp",
    "main.cpp",
    "opts.cpp",
    "parser.cpp",
    "stat.cpp",
    "utf8.cpp",
    "util.cpp",
];
/// The VM's files, `QSRCS` of GMQCC's `Makefile`.
const QCVM_FILES: [&str; 5] = ["exec.cpp", "conout.cpp", "opts.cpp", "stat.cpp", "util.cpp"];
/// What both are compiled with: the `Makefile`'s release flags, but C++14, which `exec.cpp`'s
/// `std::vector<bool>::emplace_back` needs, and no warnings.
const CXX_FLAGS: [&str; 5] = ["-std=c++14", "-O2", "-w", "-fno-exceptions", "-fno-rtti"];
/// The builtins every test is compiled with unless its template says `F: -no-defs`.
const DEFS: &str = "defs.qh";
/// The tests' directory in the archive.
const TESTS: &str = "tests";
/// What a template's tag ends with before its value, `T: -execute`.
const TAG_END: &str = ": ";

/// `oracles/gmqcc.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    gmqcc: Archive,
}

/// `oracles/gmqcc/divergences.toml`: each test whose output differs, by its template's name,
/// with the spec statement that says why.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Divergences {
    #[serde(default)]
    divergence: Vec<Divergence>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Divergence {
    test: String,
    spec: String,
}

/// Where the GMQCC oracle is built.
struct Gmqcc {
    compiler: PathBuf,
    vm: PathBuf,
    tests: PathBuf,
}

/// What a template asks of its test, its `T:` tag (`test.cpp`, `task_template_parse`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Procedure {
    Compile,
    Execute,
    Fail,
    Preprocess,
    Diagnostic,
}

impl Procedure {
    fn named(text: &str) -> Option<Self> {
        match text {
            "-compile" => Some(Self::Compile),
            "-execute" => Some(Self::Execute),
            "-fail" => Some(Self::Fail),
            "-pp" => Some(Self::Preprocess),
            "-diagnostic" => Some(Self::Diagnostic),
            _ => None,
        }
    }
}

/// Whether a test is compiled after `tests/defs.qh` (`F:`, `-no-defs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defs {
    Included,
    Left,
}

/// A test's template, the `.tmpl` file `test.cpp` reads.
#[derive(Debug)]
struct Template {
    /// The template's file name.
    name: String,
    /// `I:`, the program.
    input: String,
    /// `T:`.
    procedure: Procedure,
    /// `C:`, the compiler's arguments.
    compile: Vec<String>,
    /// `E:`, `qcvm`'s arguments before the program.
    execute: Vec<String>,
    /// `F:`.
    defs: Defs,
}

impl Template {
    /// Reads a template; `None` for one with no `I:` or `T:`.
    fn parse(name: &str, text: &str) -> Option<Self> {
        let (mut input, mut procedure) = (None, None);
        let (mut compile, mut execute, mut defs) = (Vec::new(), Vec::new(), Defs::Included);
        for line in text.lines() {
            let Some((tag, value)) = line.split_once(TAG_END) else {
                continue;
            };
            let value = value.trim();
            match tag {
                "I" => input = Some(value.to_owned()),
                "T" => procedure = Procedure::named(value),
                "C" => compile = words(value),
                "E" if value != "$null" => execute = words(value),
                "F" if value == "-no-defs" => defs = Defs::Left,
                _ => {}
            }
        }
        Some(Self {
            name: name.to_owned(),
            input: input?,
            procedure: procedure?,
            compile,
            execute,
            defs,
        })
    }

    /// The dialect the template's last `-std=` names, each setting `OPTION_STANDARD` over the
    /// one before; id's when it names none, as GMQCC's `main.cpp` starts with
    /// `opts_init("progs.dat", COMPILER_QCC, (1024 << 3))`; `fte` is `fteqcc` there
    /// (`!strcmp(argarg, "fte") || !strcmp(argarg, "fteqcc")`).
    fn dialect(&self) -> Dialect {
        match self
            .compile
            .iter()
            .rev()
            .find_map(|arg| arg.strip_prefix("-std="))
        {
            Some("gmqcc" | "default") => Dialect::Gmqcc,
            Some("fteqcc" | "fte") => Dialect::Fteqcc,
            _ => Dialect::Vanilla,
        }
    }

    /// The files compiled, in order: `defs.qh` unless left out, then the program.
    fn files(&self) -> Vec<&str> {
        match self.defs {
            Defs::Included => vec![DEFS, self.input.as_str()],
            Defs::Left => vec![self.input.as_str()],
        }
    }
}

/// The words of a template's value as `popen`'s shell splits them: at spaces, a quoted run, in
/// single or double quotes, one word.
fn words(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    for c in value.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// How one test came out.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// Both programs printed the same.
    Same,
    /// They printed differently.
    Differs { ours: String, theirs: String },
    /// qc-codegen did not compile the program.
    Refused(String),
}

/// Builds the oracle and runs the differential: every `-execute` test the same, or listed.
pub(crate) fn check(root: &Path, exec: &dyn Exec, net: &dyn Net) -> Result<bool, String> {
    if cfg!(windows) {
        return Err("the GMQCC oracle builds on Linux and macOS only".to_owned());
    }
    let gmqcc = build(root, exec, net)?;
    let listed = read_divergences(root)?;
    let work = root.join(OUT).join("gmqcc-work");
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let mut templates = Vec::new();
    for entry in
        fs::read_dir(&gmqcc.tests).map_err(|e| format!("{}: {e}", gmqcc.tests.display()))?
    {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|e| e == "tmpl") {
            let name = path
                .file_name()
                .map_or_default(|n| n.to_string_lossy().into_owned());
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            templates.extend(Template::parse(&name, &text));
        }
    }
    templates.sort_by(|a, b| a.name.cmp(&b.name));
    let (mut same, mut expected, mut failed) = (0_usize, 0_usize, Vec::new());
    for template in templates
        .iter()
        .filter(|t| t.procedure == Procedure::Execute)
    {
        let outcome = differential(exec, &gmqcc, template, &work)?;
        let spec = listed.get(&template.name);
        match (outcome, spec) {
            (Outcome::Same, None) => same = same.saturating_add(1),
            (Outcome::Same, Some(spec)) => {
                failed.push(format!(
                    "{}: the same, but listed under {spec}",
                    template.name
                ));
            }
            (_, Some(spec)) => {
                println!("diverges {} ({spec})", template.name);
                expected = expected.saturating_add(1);
            }
            (Outcome::Differs { ours, theirs }, None) => failed.push(format!(
                "{}: qc-codegen's printed {ours:?}, GMQCC's {theirs:?}",
                template.name
            )),
            (Outcome::Refused(message), None) => {
                failed.push(format!(
                    "{}: qc-codegen refused it: {message}",
                    template.name
                ));
            }
        }
    }
    for failure in &failed {
        println!("FAIL  {failure}");
    }
    println!(
        "gmqcc tests: {same} the same, {expected} listed divergences, {} failed",
        failed.len()
    );
    Ok(failed.is_empty())
}

/// The listed divergences, by test.
fn read_divergences(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let text =
        fs::read_to_string(root.join(DIVERGENCES)).map_err(|e| format!("{DIVERGENCES}: {e}"))?;
    let read: Divergences = toml::from_str(&text).map_err(|e| format!("{DIVERGENCES}: {e}"))?;
    Ok(read
        .divergence
        .into_iter()
        .map(|d| (d.test, d.spec))
        .collect())
}

/// One test through both compilers and `qcvm`.
fn differential(
    exec: &dyn Exec,
    gmqcc: &Gmqcc,
    template: &Template,
    work: &Path,
) -> Result<Outcome, String> {
    let files = template.files();
    let theirs = work.join(format!("{}.gmqcc.dat", template.name));
    let mut compile = Command::new(&gmqcc.compiler);
    compile
        .current_dir(&gmqcc.tests)
        .args(&files)
        .args(&template.compile)
        .arg("-o")
        .arg(&theirs);
    let compiled = exec
        .output(&mut compile)
        .map_err(|e| format!("{}: cannot run gmqcc: {e}", template.name))?;
    if !compiled.status.success() {
        return Err(format!(
            "{}: GMQCC did not compile it:\n{}",
            template.name,
            String::from_utf8_lossy(&compiled.stdout)
        ));
    }
    let bytes = match ours(gmqcc, template, &files)? {
        Ok(bytes) => bytes,
        Err(message) => return Ok(Outcome::Refused(message)),
    };
    let mine = work.join(format!("{}.ours.dat", template.name));
    fs::write(&mine, bytes).map_err(|e| format!("{}: {e}", mine.display()))?;
    let theirs = run(exec, gmqcc, template, &theirs)?;
    let ours = run(exec, gmqcc, template, &mine)?;
    Ok(if ours == theirs {
        Outcome::Same
    } else {
        Outcome::Differs { ours, theirs }
    })
}

/// The program qc-codegen writes for `template`, or why it wrote none.
fn ours(
    gmqcc: &Gmqcc,
    template: &Template,
    files: &[&str],
) -> Result<Result<Vec<u8>, String>, String> {
    let mut db = Db::new();
    db.set_dialect(template.dialect());
    let command_line = CommandLine::new(&template.compile);
    // `-DNAME` defines a macro before the first file, as both compilers' command lines do.
    let mut input = ModuleInput {
        defines: command_line.defines(),
        command_line,
        ..ModuleInput::default()
    };
    for (index, name) in files.iter().enumerate() {
        let path = gmqcc.tests.join(name);
        let text = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        db.set_file(FileId::new(index), PathBuf::from(name), text);
        input.compiled.push(FileId::new(index));
    }
    Ok(
        match compile_module(&mut db, &input, |id| {
            files.get(id.index()).map_or_default(|n| (*n).to_owned())
        }) {
            Ok(compiled) => codegen::bytes(&compiled),
            Err(error) => Err(format!("{error:?}")),
        },
    )
}

/// What `qcvm` prints running `program` with the template's arguments, its exit status last.
fn run(
    exec: &dyn Exec,
    gmqcc: &Gmqcc,
    template: &Template,
    program: &Path,
) -> Result<String, String> {
    let mut command = Command::new(&gmqcc.vm);
    command.args(&template.execute).arg(program);
    let output = exec
        .output(&mut command)
        .map_err(|e| format!("{}: cannot run qcvm: {e}", template.name))?;
    Ok(format!(
        "{}[{}]",
        String::from_utf8_lossy(&output.stdout),
        output.status
    ))
}

/// Fetches and builds GMQCC, unless both programs are there and the stamp of their inputs is
/// unchanged.
fn build(root: &Path, exec: &dyn Exec, net: &dyn Net) -> Result<Gmqcc, String> {
    let pins = read_pins(root)?;
    let out = root.join(OUT);
    let cache = out.join("src");
    let tree = cache.join("gmqcc");
    let bin = out.join("bin");
    for dir in [&cache, &bin] {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let gmqcc = Gmqcc {
        compiler: bin.join(Compiler::executable("gmqcc")),
        vm: bin.join(Compiler::executable("qcvm")),
        tests: tree.join(TESTS),
    };
    let cxx = cxx();
    let stamp_now = stamp(root, exec, &cxx)?;
    let stamp_file = bin.join("gmqcc-stamp");
    if gmqcc.compiler.is_file()
        && gmqcc.vm.is_file()
        && gmqcc.tests.is_dir()
        && fs::read_to_string(&stamp_file).is_ok_and(|s| s.trim() == stamp_now)
    {
        println!("oracles: gmqcc up to date in {}", bin.display());
        return Ok(gmqcc);
    }
    let members = fetch_archive(&pins.gmqcc, &cache, net)?;
    if tree.exists() {
        fs::remove_dir_all(&tree).map_err(|e| format!("{}: {e}", tree.display()))?;
    }
    unpack(members, &tree)?;
    for (files, out) in [
        (GMQCC_FILES.as_slice(), &gmqcc.compiler),
        (QCVM_FILES.as_slice(), &gmqcc.vm),
    ] {
        let mut command = Command::new(&cxx);
        command
            .current_dir(&tree)
            .args(CXX_FLAGS)
            .args(files)
            .arg("-o")
            .arg(out)
            .arg("-lm");
        let output = exec
            .output(&mut command)
            .map_err(|e| format!("cannot run {cxx}: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "build {} failed:\n{}",
                out.display(),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    fs::write(&stamp_file, stamp_now).map_err(|e| format!("{}: {e}", stamp_file.display()))?;
    println!(
        "oracles: gmqcc at {} and qcvm at {}",
        gmqcc.compiler.display(),
        gmqcc.vm.display()
    );
    Ok(gmqcc)
}

/// The C++ compiler: `CXX`, else `c++`.
fn cxx() -> String {
    std::env::var("CXX").unwrap_or_else(|_| "c++".to_owned())
}

/// A digest of the build's inputs: the pin and the C++ compiler's version.
fn stamp(root: &Path, exec: &dyn Exec, cxx: &str) -> Result<String, String> {
    let version = exec
        .output(Command::new(cxx).arg("--version"))
        .map_err(|e| format!("cannot run {cxx}: {e}"))?;
    let pins = fs::read(root.join(PINS)).map_err(|e| format!("{PINS}: {e}"))?;
    let inputs = [
        String::from_utf8_lossy(&version.stdout).into_owned(),
        format!("{PINS} {}", sha256::hex_digest(&pins)),
        CXX_FLAGS.join(" "),
    ];
    Ok(sha256::hex_digest(inputs.join("\n").as_bytes()))
}

/// Reads and checks the pin: a full commit and a whole tree SHA-256 ([`Archive::check_pin`]).
fn read_pins(root: &Path) -> Result<Pins, String> {
    let text = fs::read_to_string(root.join(PINS)).map_err(|e| format!("{PINS}: {e}"))?;
    let pins: Pins = toml::from_str(&text).map_err(|e| format!("{PINS}: {e}"))?;
    pins.gmqcc.check_pin(PINS)?;
    Ok(pins)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failure is the test failing"
    )]

    use super::*;

    #[test]
    fn a_template_reads_its_tags() {
        let text = "I: vec.qc\nD: vectors\nT: -execute\nC: -std=gmqcc -fftepp\n\
                    E: -vector '5 5 5' -float 2\nM: 5 5 5\n";
        let template = Template::parse("vec.tmpl", text).unwrap();
        assert_eq!(template.input, "vec.qc");
        assert_eq!(template.procedure, Procedure::Execute);
        assert_eq!(template.compile, ["-std=gmqcc", "-fftepp"]);
        assert_eq!(template.execute, ["-vector", "5 5 5", "-float", "2"]);
        assert_eq!(template.dialect(), Dialect::Gmqcc);
        assert_eq!(template.files(), [DEFS, "vec.qc"]);
    }

    #[test]
    fn a_template_may_leave_out_the_builtins_and_the_arguments() {
        let text = "I: a.qc\nT: -execute\nC: -std=fteqcc\nE: $null\nF: -no-defs\n";
        let template = Template::parse("a.tmpl", text).unwrap();
        assert!(template.execute.is_empty());
        assert_eq!(template.files(), ["a.qc"]);
        assert_eq!(template.dialect(), Dialect::Fteqcc);
        let fte = Template::parse("t", "I: a.qc\nT: -execute\nC: -std=fte\n").unwrap();
        assert_eq!(fte.dialect(), Dialect::Fteqcc);
        let none = Template::parse("b.tmpl", "I: b.qc\nT: -compile\nC: -O2\n").unwrap();
        assert_eq!(none.dialect(), Dialect::Vanilla);
    }

    // spec GMQ-32.1: a test naming `-std=fteqcc` or `-std=fte` is compiled under FTEQCC's
    // dialect, and one naming `-std=qcc` or no standard under id's, the compilers GMQCC emulates;
    // the last `-std=` is the one that counts
    #[test]
    fn a_template_s_standard_picks_the_real_compiler_s_dialect() {
        let dialect = |options: &str| {
            Template::parse("t", &format!("I: a.qc\nT: -execute\nC: {options}\n"))
                .unwrap()
                .dialect()
        };
        assert_eq!(dialect("-std=fteqcc -fperl-logic"), Dialect::Fteqcc);
        assert_eq!(dialect("-std=fte"), Dialect::Fteqcc);
        assert_eq!(dialect("-std=qcc"), Dialect::Vanilla);
        assert_eq!(dialect("-O2"), Dialect::Vanilla);
        assert_eq!(dialect("-std=default"), Dialect::Gmqcc);
        assert_eq!(dialect("-std=gmqcc -std=fteqcc"), Dialect::Fteqcc);
        assert_eq!(dialect("-std=fteqcc -std=qcc"), Dialect::Vanilla);
    }

    #[test]
    fn a_template_with_no_input_or_procedure_is_none() {
        assert!(Template::parse("a.tmpl", "T: -execute\n").is_none());
        assert!(Template::parse("a.tmpl", "I: a.qc\nT: -other\n").is_none());
    }

    #[test]
    fn words_keep_quoted_runs_whole() {
        assert_eq!(
            words("-vector \"8 16 32\"  -string x"),
            ["-vector", "8 16 32", "-string", "x"]
        );
        assert_eq!(words("-string ''"), ["-string", ""]);
        assert!(words("").is_empty());
    }
}
