// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qs_units::{DBounds, DVec3};
use std::path::{Path, PathBuf};

use qc_project::MemoryLoader;
use qs_map::{Brush, Item, MapFile, Surface, TexDef};

use super::{Around, Compiler, FileTimes, ID_HELP, ListedFile, SourceForm};
use crate::{Config, Dialect, Gravity, ModuleBuilt, Workbench};

/// The program the tests build: it precaches a sound, a model of block 1, a brush model and a
/// file of block 2.
const WORLD: &str = "void(string s) precache_sound = #19;\n\
                     void(string s) precache_model = #20;\n\
                     void(string s) precache_file2 = #68;\n\
                     void() worldspawn = {\n\
                     \tprecache_sound(\"a.wav\");\n\
                     \tprecache_model(\"progs/m.mdl\");\n\
                     \tprecache_model(\"maps/b.bsp\");\n\
                     \tprecache_file2(\"x.txt\");\n\
                     };\n";

/// A fresh directory for the test `name`, the project's and where its files are.
fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qs-build-options-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes `text` to `dir/name`, its directories made.
fn put(dir: &Path, name: &str, text: &[u8]) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The project in `dir` built in `dialect` with `options`.
fn build(dir: &Path, dialect: Dialect, options: &[&str]) -> ModuleBuilt {
    let mut loader = MemoryLoader::new();
    loader.insert(dir.join("progs.src"), b"progs.dat\nworld.qc\n".to_vec());
    loader.insert(dir.join("world.qc"), WORLD.as_bytes().to_vec());
    let mut workbench = Workbench::new(
        loader,
        Config {
            dialect: Some(dialect),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            ..Config::default()
        },
    );
    workbench.open_project(dir).unwrap();
    let mut built = workbench.build().unwrap();
    assert_eq!(built.len(), 1);
    built.remove(0)
}

/// Each problem's gravity, code and message.
fn problems(built: &ModuleBuilt) -> Vec<(Gravity, &str, &str)> {
    built
        .problems
        .iter()
        .map(|p| (p.gravity, p.code.as_str(), p.message.as_str()))
        .collect()
}

// spec PRJ-2.18: id's `-help` or `-?`, in any case, prints its usage instead of compiling, and
// FTEQCC's help options print its own; neither writes the program
#[test]
fn the_help_is_printed_instead_of_compiling() {
    let dir = root("help");
    for ask in ["-help", "-?", "-HELP"] {
        let built = build(&dir, Dialect::Vanilla, &[ask]);
        assert!(!built.built, "{ask}");
        assert_eq!(built.printed, ID_HELP);
        assert!(built.problems.is_empty());
    }
    let built = build(&dir, Dialect::Fteqcc, &["--help"]);
    assert!(!built.built);
    assert!(built.printed.starts_with("Compile args:\n"));
    assert!(!built.output.exists());
}

// spec FTEF-14.89: FTEQCC's command line warns against "cmdline", at no place in a file, and the
// module is built
// spec QCD-7.117: the command line's warnings with no name are W0117 at no construct, after
// "cmdline: "
// spec FTEF-14.90: a command-line error stops the build
#[test]
fn the_command_lines_messages_are_problems() {
    let dir = root("messages");
    let built = build(&dir, Dialect::Fteqcc, &["-Fbogus"]);
    assert!(built.built);
    assert_eq!(
        problems(&built),
        [(
            Gravity::Warning,
            "W0117",
            "cmdline: Unrecognised flag parameter (-Fbogus)"
        )]
    );
    assert!(built.problems[0].place.is_none());
    let built = build(&dir, Dialect::Fteqcc, &["-D=1", "-Fbogus"]);
    assert!(!built.built);
    assert_eq!(built.problems.len(), 2);
    assert_eq!(built.problems[0].gravity, Gravity::Error);
    // id's `qcc` says nothing of an option it does not know.
    assert!(
        build(&dir, Dialect::Vanilla, &["-Fbogus"])
            .problems
            .is_empty()
    );
}

// spec QC-25.8: `-asm NAME...` lists each function named up to the next option after compiling,
// and a name no function has stops the build before the program is written
#[test]
fn asm_lists_the_named_functions() {
    let dir = root("asm");
    let built = build(
        &dir,
        Dialect::Vanilla,
        &["-asm", "worldspawn", "-x", "nothing"],
    );
    assert!(built.built);
    assert!(built.printed.starts_with("Statements for worldspawn:\n"));
    assert!(built.printed.ends_with(" : DONE       \n"));
    let dir = root("asm-unknown");
    let built = build(&dir, Dialect::Vanilla, &["-asm", "worldspawn", "nothing"]);
    assert!(!built.built);
    assert!(built.printed.starts_with("Statements for worldspawn:\n"));
    assert_eq!(
        problems(&built),
        [(Gravity::Error, "qcc", r#"No function names "nothing""#)]
    );
    assert!(!built.output.exists());
    // Under FTEQCC `-asm` is no option of its.
    let built = build(&dir, Dialect::Fteqcc, &["-asm"]);
    assert!(built.printed.is_empty());
    assert_eq!(
        problems(&built),
        [(
            Gravity::Warning,
            "W0117",
            "cmdline: Unrecognised parameter (-asm)"
        )]
    );
}

// spec QC-26.6: `-copy SRC DEST` copies each precached file of block 1 from SRC to DEST, sounds
// under `sound/` first, then models, then files, after printing the counts
#[test]
fn copy_copies_block_one() {
    let dir = root("copy");
    put(&dir, "src/sound/a.wav", b"wav");
    put(&dir, "src/progs/m.mdl", b"mdl");
    put(&dir, "src/maps/b.bsp", b"bsp");
    let built = build(&dir, Dialect::Vanilla, &["-copy", "src", "dest/"]);
    assert!(built.built, "{:?}", built.problems);
    assert_eq!(
        built.printed,
        "  1 unique precache_sounds\n  2 unique precache_models\n\
         src/sound/a.wav to dest/sound/a.wav\n\
         src/progs/m.mdl to dest/progs/m.mdl\n\
         src/maps/b.bsp to dest/maps/b.bsp\n"
    );
    assert_eq!(std::fs::read(dir.join("dest/sound/a.wav")).unwrap(), b"wav");
    assert_eq!(std::fs::read(dir.join("dest/maps/b.bsp")).unwrap(), b"bsp");
    assert!(!dir.join("dest/x.txt").exists());
}

// spec QC-26.6, PRJ-2.18: a file `-copy` cannot open is `Error`, which ends the run after the
// program is written, so the module is built with the error
#[test]
fn copy_stops_at_a_missing_file() {
    let dir = root("copy-missing");
    put(&dir, "src/sound/a.wav", b"wav");
    let built = build(&dir, Dialect::Vanilla, &["-copy", "src", "dest"]);
    assert!(built.built);
    assert!(built.output.exists());
    let [(Gravity::Error, "qcc", message)] = problems(&built)[..] else {
        panic!("{:?}", built.problems);
    };
    assert!(
        message.starts_with("Error opening src/progs/m.mdl: "),
        "{message}"
    );
    assert!(
        built
            .printed
            .ends_with("src/progs/m.mdl to dest/progs/m.mdl\n")
    );
}

// spec QC-26.6: `-pak SRC PAK` packs block 1 into PAK, `.pak` added, listing each file and the
// total; `-pak2` packs block 2 and wins over `-pak`; without both values neither is an option
#[test]
fn pak_packs_a_block() {
    let dir = root("pak");
    put(&dir, "src/sound/a.wav", b"wav!");
    put(&dir, "src/progs/m.mdl", b"mdl");
    put(&dir, "src/maps/b.bsp", b"bsp");
    put(&dir, "src/x.txt", b"text");
    let built = build(&dir, Dialect::Vanilla, &["-pak", "src", "out"]);
    assert!(built.built, "{:?}", built.problems);
    let pak = qs_pak::Pak::read(&std::fs::read(dir.join("out.pak")).unwrap()).unwrap();
    let names: Vec<&[u8]> = pak.entries().iter().map(|e| e.name()).collect();
    assert_eq!(names, [&b"sound/a.wav"[..], b"progs/m.mdl", b"maps/b.bsp"]);
    let lines: Vec<&str> = built.printed.lines().collect();
    assert_eq!(lines[2], format!("{:>64} : {:7}", "sound/a.wav", 4));
    assert_eq!(
        lines[5],
        format!("3 files packed in 10 bytes ({} crc)", pak.directory_crc())
    );
    let built = build(
        &dir,
        Dialect::Vanilla,
        &["-pak", "src", "one.pak", "-pak2", "src", "two"],
    );
    assert!(built.built);
    let pak = qs_pak::Pak::read(&std::fs::read(dir.join("two.pak")).unwrap()).unwrap();
    assert_eq!(pak.entries().len(), 1);
    assert!(!dir.join("one.pak").exists());
    let built = build(&dir, Dialect::Vanilla, &["-pak", "src"]);
    assert!(built.printed.is_empty());
}

// spec QC-26.6: the pak is made before any file is read, so a file that cannot be opened leaves it
// holding a zeroed header and the files packed before, and a pak that cannot be made is "Error
// opening" it; the program is written either way
#[test]
fn pak_stops_at_a_missing_file() {
    let dir = root("pak-missing");
    put(&dir, "src/sound/a.wav", b"wav!");
    let built = build(&dir, Dialect::Vanilla, &["-pak", "src", "out"]);
    assert!(built.built);
    assert!(built.output.exists());
    let [(Gravity::Error, "qcc", message)] = problems(&built)[..] else {
        panic!("{:?}", built.problems);
    };
    assert!(
        message.starts_with("Error opening src/progs/m.mdl: "),
        "{message}"
    );
    let mut expected = vec![0; 12];
    expected.extend_from_slice(b"wav!");
    assert_eq!(std::fs::read(dir.join("out.pak")).unwrap(), expected);
    let built = build(&dir, Dialect::Vanilla, &["-pak", "src", "no/such/dir/out"]);
    let [(Gravity::Error, "qcc", message)] = problems(&built)[..] else {
        panic!("{:?}", built.problems);
    };
    assert!(
        message.starts_with("Error opening no/such/dir/out.pak: "),
        "{message}"
    );
}

// spec QC-26.7: `-bspmodels GAMEDIR` runs id's `qbsp` and `light -extra` on each precached `.bsp`
// model's `.map` under GAMEDIR, and prints a map that does not compile and goes on
#[test]
fn bspmodels_compiles_each_brush_model() {
    let dir = root("bspmodels");
    let built = build(&dir, Dialect::Vanilla, &["-bspmodels", "game"]);
    assert!(built.built);
    let lines: Vec<&str> = built.printed.lines().collect();
    assert_eq!(lines[0], "qbsp game/maps/b ; light -extra game/maps/b");
    assert!(lines[1].contains("b.map"), "{}", lines[1]);
    let surface = Surface {
        texture: b"crate".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    };
    let mut map = MapFile::parse(b"{\n\"classname\" \"worldspawn\"\n}\n").unwrap();
    let brush = Brush::cuboid(
        DBounds::new(DVec3::splat(0.0), DVec3::splat(32.0)),
        &surface,
    )
    .unwrap();
    map.entities[0].items.push(Item::Brush(brush));
    put(&dir, "game/maps/b.map", &map.to_bytes());
    let built = build(&dir, Dialect::Vanilla, &["-bspmodels", "game"]);
    assert!(built.built);
    assert_eq!(
        built.printed,
        "qbsp game/maps/b ; light -extra game/maps/b\n"
    );
    assert!(dir.join("game/maps/b.bsp").exists());
    // spec PRJ-2.18: the program is written before `-bspmodels` stops, so the module is built
    let built = build(&dir, Dialect::Vanilla, &["-bspmodels"]);
    assert!(built.built);
    assert_eq!(
        problems(&built),
        [(
            Gravity::Error,
            "qcc",
            "-bspmodels must preceed a game directory"
        )]
    );
}

// spec FTEF-14.90: FTEQCC's line has the module's `-D` options from `quakec.toml` before its own,
// so an option that gives one of them another body is Q207 against "cmdline", once
#[test]
fn an_option_redefining_a_module_define_warns() {
    let dir = root("redefine");
    put(
        &dir,
        "quakec.toml",
        b"[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\ndialect = \"fteqcc\"\n\
          defines = [\"A=1\"]\noptions = [\"-DA=2\", \"-DB\"]\n",
    );
    let mut loader = MemoryLoader::new();
    loader.insert(
        dir.join("quakec.toml"),
        std::fs::read(dir.join("quakec.toml")).unwrap(),
    );
    loader.insert(dir.join("progs.src"), b"progs.dat\nworld.qc\n".to_vec());
    loader.insert(dir.join("world.qc"), WORLD.as_bytes().to_vec());
    let mut workbench = Workbench::new(loader, Config::default());
    workbench.open_project(&dir).unwrap();
    let built = workbench.build().unwrap().remove(0);
    assert!(built.built);
    assert_eq!(
        problems(&built),
        [(
            Gravity::Warning,
            "W0207",
            "cmdline: Duplicate definition for Precompiler constant A"
        )]
    );
}

/// Sets the time `path` was changed to `seconds` after the epoch.
fn changed_at(path: &Path, seconds: u64) {
    let time = std::time::UNIX_EPOCH
        .checked_add(std::time::Duration::from_secs(seconds))
        .unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

/// What `filetimes` finds for `files` in `dir` against `dir/progs.dat`, with `args`.
fn file_times(dir: &Path, args: &[&str], form: SourceForm, files: &[&str]) -> FileTimes {
    let line = qc_preproc::CommandLine::new(args);
    let around = Around {
        options: &[],
        compiler: Compiler::Fteqcc,
        base: dir,
        line: &line,
        defines: &[],
        include_dirs: &[],
    };
    let paths: Vec<PathBuf> = files.iter().map(|f| dir.join(f)).collect();
    let listed: Vec<ListedFile<'_>> = files
        .iter()
        .zip(&paths)
        .map(|(name, path)| ListedFile {
            name,
            path: Some(path),
        })
        .collect();
    around.file_times(&dir.join("progs.dat"), form, &listed)
}

// spec FTEF-21.43: under `filetimes` a list-form module is compiled only when a listed file
// cannot be read or changed in a later second than the program, the first such file named
#[test]
fn filetimes_compiles_only_what_changed() {
    let dir = root("filetimes");
    let on = ["-Ffiletimes"];
    put(&dir, "a.qc", b"");
    put(&dir, "b.qc", b"");
    assert_eq!(
        file_times(&dir, &on, SourceForm::List, &["a.qc"]),
        FileTimes::Unchecked,
        "no program yet"
    );
    put(&dir, "progs.dat", b"");
    changed_at(&dir.join("progs.dat"), 2000);
    changed_at(&dir.join("a.qc"), 2000);
    changed_at(&dir.join("b.qc"), 1000);
    assert_eq!(
        file_times(&dir, &on, SourceForm::List, &["a.qc", "b.qc"]),
        FileTimes::Unchanged
    );
    changed_at(&dir.join("b.qc"), 2001);
    assert_eq!(
        file_times(&dir, &on, SourceForm::List, &["a.qc", "b.qc"]),
        FileTimes::Changed("b.qc".to_owned())
    );
    assert_eq!(
        file_times(&dir, &on, SourceForm::List, &["gone.qc", "b.qc"]),
        FileTimes::Changed("gone.qc".to_owned())
    );
    assert_eq!(
        file_times(&dir, &[], SourceForm::List, &["b.qc"]),
        FileTimes::Unchecked
    );
    assert_eq!(
        file_times(&dir, &on, SourceForm::Preprocessed, &["b.qc"]),
        FileTimes::Unsupported
    );
}

// spec FTEF-21.43: an unchanged module prints "No changes" and keeps its program
#[test]
fn an_unchanged_module_is_not_compiled_again() {
    let dir = root("unchanged");
    put(&dir, "progs.src", b"progs.dat\nworld.qc\n");
    put(&dir, "world.qc", WORLD.as_bytes());
    let mut workbench = Workbench::new(
        qc_project::FsLoader,
        Config {
            dialect: Some(Dialect::Fteqcc),
            options: vec!["-Ffiletimes".to_owned()],
            ..Config::default()
        },
    );
    workbench.open_project(&dir).unwrap();
    let first = workbench.build().unwrap().remove(0);
    assert!(first.built, "{:?}", first.problems);
    changed_at(&first.output, 4_000_000_000);
    let second = workbench.build().unwrap().remove(0);
    assert!(second.built);
    assert_eq!(second.printed, "No changes\n");
}
