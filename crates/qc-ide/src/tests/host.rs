// SPDX-License-Identifier: GPL-3.0-or-later

//! The analysis host: open files, files no module compiles, and project changes.

use std::path::Path;

use qc_project::MemoryLoader;

use super::{ProjectSpec, host, nth, one, path};
use crate::host::overlay::directive_lines;
use crate::{AnalysisHost, Config};

// spec QC-12.5: an open file's text replaces the text on disk until it is closed
#[test]
fn an_overlay_replaces_the_text_on_disk() {
    let mut host = one("float a;\n");
    let edited = "float b;\nvoid() f = { b = 1; };\n";
    host.set_overlay(&path("a.qc"), edited.as_bytes()).unwrap();
    assert_eq!(host.text(&path("a.qc")), Some(edited.as_bytes().to_vec()));
    assert!(
        host.definition(&path("a.qc"), nth(edited, "b", 1))
            .is_some()
    );
    host.remove_overlay(&path("a.qc")).unwrap();
    assert_eq!(host.text(&path("a.qc")), Some(b"float a;\n".to_vec()));
    assert_eq!(host.definition(&path("a.qc"), nth(edited, "b", 1)), None);
    // Closing a file that is not open changes nothing.
    host.remove_overlay(&path("a.qc")).unwrap();
}

// spec QC-12.5: a file no module compiles is analysed on its own while it is open
#[test]
fn an_open_file_no_module_compiles() {
    let mut host = one("");
    let text = "float x;\nvoid() f = { x = 1; };\n";
    host.set_overlay(&path("scratch.qc"), text.as_bytes())
        .unwrap();
    assert!(host.files().contains(&path("scratch.qc")));
    assert!(
        host.definition(&path("scratch.qc"), nth(text, "x", 1))
            .is_some()
    );
    host.remove_overlay(&path("scratch.qc")).unwrap();
    assert!(!host.files().contains(&path("scratch.qc")));
}

// spec PRJ-4.5: a module's source that cannot be read is an error; once the file is there,
// given as an editor's text, the module compiles it: it is no file on its own
#[test]
fn a_listed_file_made_later_joins_its_module() {
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "float a;\n")],
        extra: &[("progs.src", "../progs.dat\na.qc\nnew.qc\n")],
        ..ProjectSpec::default()
    });
    assert_eq!(
        host.project_modules()[0].names,
        ["a.qc"],
        "new.qc cannot be read yet"
    );
    host.set_overlay(
        &path("new.qc"),
        b"float b;\nvoid() f = { b = a; };\n".as_ref(),
    )
    .unwrap();
    let modules = host.project_modules();
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].names, ["a.qc", "new.qc"]);
    // It is read in its module, after a.qc, whose name it uses.
    assert!(host.diagnostics(&path("new.qc")).is_empty());
    // A file no project file names is still analysed on its own.
    host.set_overlay(&path("loose.qc"), b"float c;\n".as_ref())
        .unwrap();
    assert_eq!(host.project_modules()[0].names, ["a.qc", "new.qc"]);
    assert!(host.files().contains(&path("loose.qc")));
}

// spec QC-12.5: only a file that may be QuakeC is analysed on its own: an open file of another
// kind, such as a script or a text, has no QuakeC problems
#[test]
fn an_open_file_that_is_no_quakec_is_not_analysed() {
    let mut host = one("");
    for name in ["tools/px.py", "notes.txt", "maps/room.map", "README"] {
        host.set_overlay(&path(name), b"import sys\n".as_ref())
            .unwrap();
        assert!(!host.files().contains(&path(name)), "{name}");
        assert!(host.diagnostics(&path(name)).is_empty(), "{name}");
        // Its text is still the editor's.
        assert_eq!(
            host.text(&path(name)),
            Some(b"import sys\n".to_vec()),
            "{name}"
        );
    }
    for name in ["scratch.qc", "defs.QH", "shared.h", "frames.inc"] {
        host.set_overlay(&path(name), b"float x\n".as_ref())
            .unwrap();
        assert!(host.files().contains(&path(name)), "{name}");
    }
}

// spec PRJ-4.1: editing the progs.src changes which files the module compiles
#[test]
fn editing_the_progs_src_reads_the_project_again() {
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "float a;\n")],
        extra: &[("b.qc", "float b;\n")],
        ..ProjectSpec::default()
    });
    assert!(!host.files().contains(&path("b.qc")));
    host.set_overlay(&path("progs.src"), b"../progs.dat\na.qc\nb.qc\n".as_ref())
        .unwrap();
    assert!(host.files().contains(&path("b.qc")));
    assert_eq!(host.text(&path("missing.qc")), None);
    host.remove_overlay(&path("progs.src")).unwrap();
    assert!(!host.files().contains(&path("b.qc")));
}

// spec PRJ-5.1: typing an `#include` line in an open file reads the module's files again, so
// a name the included file declares resolves, and deleting the line makes it unknown again,
// with no save between
#[test]
fn typing_an_include_reads_the_modules_files_again() {
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "void() f = { x = 1; };\n")],
        extra: &[("b.qh", "float x;\n")],
        ..ProjectSpec::default()
    });
    let plain = "void() f = { x = 1; };\n";
    let at = |text: &str| nth(text, "x", 0);
    assert_eq!(host.definition(&path("a.qc"), at(plain)), None);
    let included = "#include \"b.qh\"\nvoid() f = { x = 1; };\n";
    host.set_overlay(&path("a.qc"), included.as_bytes())
        .unwrap();
    assert!(host.files().contains(&path("b.qh")));
    assert!(host.definition(&path("a.qc"), at(included)).is_some());
    // An edit that leaves the directive lines alone keeps the graph.
    let renamed = "#include \"b.qh\"\nvoid() g = { x = 1; };\n";
    host.set_overlay(&path("a.qc"), renamed.as_bytes()).unwrap();
    assert!(host.definition(&path("a.qc"), at(renamed)).is_some());
    host.set_overlay(&path("a.qc"), plain.as_bytes()).unwrap();
    assert!(!host.files().contains(&path("b.qh")));
    assert_eq!(host.definition(&path("a.qc"), at(plain)), None);
    // Closing the file goes back to its text on disk, and the graph with it.
    host.set_overlay(&path("a.qc"), included.as_bytes())
        .unwrap();
    host.remove_overlay(&path("a.qc")).unwrap();
    assert!(!host.files().contains(&path("b.qh")));
}

// spec PRJ-1.2: a directory with no project is no error, and a bad project file is
#[test]
fn opening_a_directory() {
    let mut empty = AnalysisHost::new(MemoryLoader::new(), Config::default());
    empty.open(Path::new("/p")).unwrap();
    assert!(empty.files().is_empty());
    let mut loader = MemoryLoader::new();
    loader.insert(path("quakec.toml"), b"[project\n".to_vec());
    let mut bad = AnalysisHost::new(loader, Config::default());
    assert!(bad.open(Path::new("/p")).is_err());
    assert!(bad.files().is_empty());
    assert!(
        bad.set_overlay(&path("quakec.toml"), b"also bad [".as_ref())
            .is_err()
    );
}

// spec QC-12.5: reading the project again keeps a module whose files are unchanged, and reads
// again only the files that changed on disk
#[test]
fn reloading_keeps_unchanged_modules() {
    let mut host = one("float a;\nvoid() f = { a = 1; };\n");
    let before = host.diagnostics(&path("a.qc"));
    assert!(before.is_empty());
    // A second text parsed, so the count of a database made anew would be lower.
    host.set_overlay(&path("a.qc"), b"float a;\nvoid() f = { a = 2; };\n")
        .unwrap();
    assert!(host.diagnostics(&path("a.qc")).is_empty());
    let parses = host.modules[0].db.counts().parse;
    assert!(parses > 1);
    host.reload().unwrap();
    assert!(host.diagnostics(&path("a.qc")).is_empty());
    // The kept database parsed nothing again.
    assert_eq!(host.modules[0].db.counts().parse, parses);
}

// spec PRJ-3.7, QC-25.4: each project module is given to the build with its name, its output
// and each file named as its `progs.src` lists it; a file no module compiles is not built
#[test]
fn the_build_gets_each_project_module() {
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "float a;\n"), ("sub/b.qc", "float b;\n")],
        ..ProjectSpec::default()
    });
    host.set_overlay(&path("loose.qc"), b"float c;\n".as_ref())
        .unwrap();
    let modules = host.project_modules();
    assert_eq!(modules.len(), 1, "the loose file is not a module to build");
    let module = &modules[0];
    assert_eq!(module.name, "progs");
    assert_eq!(module.output, path("build/p/progs.dat"));
    assert_eq!(module.names, ["a.qc", "sub/b.qc"]);
    assert_eq!(module.input.compiled.len(), 2);
}

// spec PRJ-2.13: the host answers the open project's base, as its project file reads when it
// is read again: none for a project file that names none, a bare project, no project and a
// project file that no longer reads
#[test]
fn the_host_answers_the_projects_base() {
    const BUILT_ON: &[(&str, &str)] = &[(
        "quakec.toml",
        "[project]\nbase = \"mg3\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )];
    let mut built_on = host(&ProjectSpec {
        extra: BUILT_ON,
        ..ProjectSpec::default()
    });
    assert_eq!(built_on.project_base(), Some("mg3"));
    assert_eq!(host(&ProjectSpec::default()).project_base(), None, "bare");
    let nothing = AnalysisHost::new(MemoryLoader::new(), Config::default());
    assert_eq!(nothing.project_base(), None);

    // The project file as it is typed: another base, none, then one that does not read.
    let edit = |host: &mut AnalysisHost<MemoryLoader>, project: &str| {
        let text = format!("{project}[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n");
        host.set_overlay(&path("quakec.toml"), text.as_bytes())
    };
    edit(&mut built_on, "[project]\nbase = \"rogue\"\n\n").unwrap();
    assert_eq!(built_on.project_base(), Some("rogue"));
    edit(&mut built_on, "").unwrap();
    assert_eq!(built_on.project_base(), None);
    edit(&mut built_on, "[project]\nbase = \"mg1\"\n\n").unwrap();
    assert_eq!(built_on.project_base(), Some("mg1"));
    assert!(edit(&mut built_on, "[project]\nbase = \"id1\"\n\n").is_err());
    assert_eq!(built_on.project_base(), None);
}

// spec PRJ-2.17: the editor's dialect reads a project with no `quakec.toml`; a project file's
// dialect, vanilla when it names none, wins over it
#[test]
fn a_project_files_dialect_wins_over_the_editors() {
    const FILES: &[(&str, &str)] = &[("a.qc", "void() f = { float x = 1; x += 2; };\n")];
    const NAMES_NONE: &[(&str, &str)] = &[(
        "quakec.toml",
        "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )];
    let errors = |extra: &'static [(&'static str, &'static str)]| {
        let mut host = host(&ProjectSpec {
            files: FILES,
            extra,
            dialect: Some(qc_project::Dialect::Fteqcc),
            ..ProjectSpec::default()
        });
        host.diagnostics(&path("a.qc"))
            .iter()
            .filter(|d| d.is_error())
            .count()
    };
    assert_eq!(errors(&[]), 0, "a bare project takes the editor's");
    assert!(errors(NAMES_NONE) > 0, "the project file's default wins");
}

// spec PRJ-2.9: the editor's target is a bare project's; a project file's target, id's engine
// when it names none, wins over it, so a builtin id's engine lacks is still W0311 there
#[test]
fn a_project_files_target_wins_over_the_editors() {
    const FILES: &[(&str, &str)] = &[(
        "a.qc",
        "void() print_it = #0:ex_bprint;\nvoid() f = { print_it(); };\n",
    )];
    const NAMES_NO_TARGET: &[(&str, &str)] = &[(
        "quakec.toml",
        "[project]\ndialect = \"fteqcc\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )];
    let w0311 = |extra: &'static [(&'static str, &'static str)]| {
        let mut host = host(&ProjectSpec {
            files: FILES,
            extra,
            dialect: Some(qc_project::Dialect::Fteqcc),
            target: Some(qc_project::Target::Rerelease),
        });
        host.diagnostics(&path("a.qc"))
            .iter()
            .filter(|d| d.code == qc_diag::Code::W0311)
            .count()
    };
    assert_eq!(w0311(&[]), 0, "a bare project takes the editor's target");
    assert_eq!(w0311(NAMES_NO_TARGET), 1, "the project file's default wins");
}

// spec PRJ-2.9, QC-12.5: a target changed in the project file checks the project's modules again
// against the new target's engine, both ways
#[test]
fn a_changed_target_checks_the_modules_again() {
    let manifest = |target: &str| {
        format!(
            "[project]\ndialect = \"fteqcc\"\ntarget = \"{target}\"\n\n[[module]]\n\
             kind = \"ssqc\"\nsrc = \"progs.src\"\n"
        )
    };
    let mut host = host(&ProjectSpec {
        files: &[(
            "a.qc",
            "void() print_it = #0:ex_bprint;\nvoid() f = { print_it(); };\n",
        )],
        extra: &[("quakec.toml", &manifest("rerelease"))],
        ..ProjectSpec::default()
    });
    let mut missing = |target: &str| {
        host.set_overlay(&path("quakec.toml"), manifest(target).as_bytes())
            .unwrap();
        host.diagnostics(&path("a.qc"))
            .iter()
            .filter(|d| d.code == qc_diag::Code::W0311)
            .count()
    };
    assert_eq!(missing("rerelease"), 0);
    assert_eq!(missing("quake"), 1);
    assert_eq!(missing("rerelease"), 0);
}

// spec ENGT-3.17: the server's modules are given in the order declared, each with its game and
// engine, and the client's are not among them
#[test]
fn the_server_modules_have_their_engines() {
    let module = |kind: &str, output: &str, target: &str| {
        format!(
            "[[module]]\nname = \"{output}\"\nkind = \"{kind}\"\nsrc = \"progs.src\"\noutput = \"{output}\"\n\
             target = \"{target}\"\n\n"
        )
    };
    let manifest = [
        module("ssqc", "hard.dat", "vkquake"),
        module("csqc", "csprogs.dat", "fte"),
        module("ssqc", "progs.dat", "quake"),
    ]
    .concat();
    let host = host(&ProjectSpec {
        files: &[("a.qc", "float x;\n")],
        extra: &[("quakec.toml", &manifest)],
        ..ProjectSpec::default()
    });
    let modules: Vec<_> = host
        .server_modules()
        .map(|(name, profile)| (name.to_owned(), profile.engine()))
        .collect();
    assert_eq!(
        modules,
        [
            ("hard.dat".to_owned(), qc_progs::Engine::VkQuake),
            ("progs.dat".to_owned(), qc_progs::Engine::Vanilla)
        ]
    );
}

// spec PRJ-5.1: the lines that may be directives are read after a byte order mark, with a `\`
// joining the next line; PRJ-5.3: every line of an `#includelist` names files
#[test]
fn the_lines_an_edit_rereads_the_graph_for() {
    let lines = |text: &str| directive_lines(text.as_bytes());
    assert_eq!(
        lines("\u{feff}#include \"b.qh\"\nfloat x;\n")[0],
        b"#include \"b.qh\""
    );
    assert_ne!(
        lines("#include \\\n\"b.qh\"\n"),
        lines("#include \\\n\"c.qh\"\n")
    );
    assert_ne!(
        lines("#includelist\na.qc\n#endlist\n"),
        lines("#includelist\na.qc\nb.qc\n#endlist\n")
    );
    assert_eq!(
        lines("float a;\n#define X\n"),
        lines("float b;\n#define X\n")
    );
}

// spec PRJ-5.3: typing an entry in an open file's `#includelist` adds the file to the module
#[test]
fn typing_an_includelist_entry_reads_the_modules_files_again() {
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "#includelist\n#endlist\n")],
        extra: &[("b.qc", "float y;\n")],
        dialect: Some(qc_project::Dialect::Fteqcc),
        ..ProjectSpec::default()
    });
    assert!(!host.files().contains(&path("b.qc")));
    host.set_overlay(&path("a.qc"), b"#includelist\nb.qc\n#endlist\n".as_ref())
        .unwrap();
    assert!(host.files().contains(&path("b.qc")));
}

// spec QC-12.5: a file made while the project file does not open is analysed on its own, as
// any file no module compiles
#[test]
fn a_file_made_while_the_project_does_not_open_is_analysed() {
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "float x;\n")],
        ..ProjectSpec::default()
    });
    assert!(
        host.set_overlay(&path("quakec.toml"), b"bad [".as_ref())
            .is_err()
    );
    let text = "float y;\nvoid() g = { y = 1; };\n";
    host.set_overlay(&path("scratch.qc"), text.as_bytes())
        .unwrap();
    assert!(host.files().contains(&path("scratch.qc")));
    assert!(
        host.definition(&path("scratch.qc"), nth(text, "y", 1))
            .is_some()
    );
}

// spec PRJ-1.2: an edit to a QuakeC file while the project file does not open keeps the
// analysis, and is no error
#[test]
fn a_directive_edit_while_the_project_does_not_open_keeps_the_analysis() {
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "float x;\nvoid() f = { x = 1; };\n")],
        extra: &[("b.qh", "float z;\n")],
        ..ProjectSpec::default()
    });
    assert!(
        host.set_overlay(&path("quakec.toml"), b"bad [".as_ref())
            .is_err()
    );
    let text = "#include \"b.qh\"\nfloat x;\nvoid() f = { x = 1; };\n";
    assert!(host.set_overlay(&path("a.qc"), text.as_bytes()).is_ok());
}

// spec PRJ-2.19: a GMQCC module's settings file, as it is typed, sets the module's options:
// editing it reads the project again
#[test]
fn editing_a_gmqcc_settings_file_reads_the_project_again() {
    const GMQCC: &[(&str, &str)] = &[
        (
            "quakec.toml",
            "[project]\ndialect = \"gmqcc\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
        ),
        ("gmqcc.ini", "[warnings]\nMISSING_RETURN_VALUES = 0\n"),
    ];
    let mut host = host(&ProjectSpec {
        files: &[("a.qc", "float f() { };\n")],
        extra: GMQCC,
        ..ProjectSpec::default()
    });
    let codes = |host: &mut AnalysisHost<MemoryLoader>, file: &str| {
        host.diagnostics(&path(file))
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>()
    };
    assert_eq!(codes(&mut host, "a.qc"), []);
    assert_eq!(codes(&mut host, "gmqcc.ini"), [qc_diag::Code::W0403]);
    host.set_overlay(&path("gmqcc.ini"), b"; none\n".as_ref())
        .unwrap();
    assert_eq!(
        codes(&mut host, "a.qc"),
        [qc_diag::Code::E0384, qc_diag::Code::E0385]
    );
    assert_eq!(codes(&mut host, "gmqcc.ini"), []);
    host.remove_overlay(&path("gmqcc.ini")).unwrap();
    assert_eq!(codes(&mut host, "a.qc"), []);
}

// spec ENGT-3.17, PRJ-3.15: a QuakeWorld project's module is checked against QuakeWorld's table,
// so multicast (#82) is no W0311 there, whether the project file names the game or the module
// declares qwprogs.dat; a Quake project's is checked against its target's, which lacks it
#[test]
fn a_quakeworld_module_is_checked_against_quakeworlds_table() {
    const FILES: &[(&str, &str)] = &[(
        "a.qc",
        "void(vector where, float set) multicast = #82;\nvoid() f = { multicast('0 0 0', 1); };\n",
    )];
    const NAMES_QW: &[(&str, &str)] = &[(
        "quakec.toml",
        "[project]\ngame = \"quakeworld\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )];
    const DECLARES_QW: &[(&str, &str)] = &[("progs.src", "qwprogs.dat\na.qc\n")];
    let w0311 = |extra: &'static [(&'static str, &'static str)]| {
        let mut host = host(&ProjectSpec {
            files: FILES,
            extra,
            ..ProjectSpec::default()
        });
        let count = host
            .diagnostics(&path("a.qc"))
            .iter()
            .filter(|d| d.code == qc_diag::Code::W0311)
            .count();
        (count, host.game())
    };
    assert_eq!(w0311(&[]), (1, qc_progs::Game::Quake));
    assert_eq!(w0311(NAMES_QW), (0, qc_progs::Game::QuakeWorld));
    assert_eq!(w0311(DECLARES_QW), (0, qc_progs::Game::QuakeWorld));
}

// spec ENGT-3.17, ENGT-3.18: a QuakeWorld or Hexen II project for FTEQW is checked against FTEQW's
// table for the game, which has both the game's builtins and FTEQW's; for a target whose engine
// does not play the game, against the game's own, which has no FTEQW builtin
#[test]
fn a_project_for_fteqw_is_checked_against_fteqws_table_for_its_game() {
    let missing = |game: &str, target: &str| {
        let manifest = format!(
            "[project]\ngame = \"{game}\"\ntarget = \"{target}\"\n\n[[module]]\nkind = \"ssqc\"\n\
             src = \"progs.src\"\n"
        );
        let mut host = host(&ProjectSpec {
            files: &[(
                "a.qc",
                "void(vector where, float set) own = #82;\n\
                 float(float size, float type) hash = #287;\n\
                 void() f = { own('0 0 0', 1); hash(1, 0); };\n",
            )],
            extra: &[("quakec.toml", &manifest)],
            ..ProjectSpec::default()
        });
        host.diagnostics(&path("a.qc"))
            .iter()
            .filter(|d| d.code == qc_diag::Code::W0311)
            .count()
    };
    assert_eq!(missing("quakeworld", "fte"), 0);
    assert_eq!(missing("hexen2", "fte"), 0);
    assert_eq!(missing("quakeworld", "ironwail"), 1, "FTEQW's #287");
    assert_eq!(missing("hexen2", "ironwail"), 1, "FTEQW's #287");
}

// spec ENGT-3.19, QCD-7.126: a target whose engine does not play the game is a warning on the
// project file that names the engine used instead; a target that does, and `quake`, give none
#[test]
fn a_target_that_does_not_play_the_game_is_a_warning() {
    let found = |game: &str, target: &str| {
        let manifest = format!(
            "[project]\ngame = \"{game}\"\ntarget = \"{target}\"\n\n[[module]]\nkind = \"ssqc\"\n\
             src = \"progs.src\"\n"
        );
        let mut host = host(&ProjectSpec {
            files: &[("a.qc", "void() f = {};\n")],
            extra: &[("quakec.toml", &manifest)],
            ..ProjectSpec::default()
        });
        host.diagnostics(&path("quakec.toml"))
            .iter()
            .map(|d| (d.code, d.message.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        found("hexen2", "quakespasm"),
        [(
            qc_diag::Code::W0404,
            "the QuakeSpasm engine does not play Hexen II; the Hexen II engine is used instead"
                .to_owned()
        )]
    );
    assert!(!qc_diag::Code::W0404.is_error());
    for (game, target) in [
        ("hexen2", "fte"),
        ("hexen2", "quake"),
        ("quake", "quakespasm"),
    ] {
        assert_eq!(found(game, target), [], "{game} for {target}");
    }
}

/// A program header naming the system definitions whose CRC is `crc`, as a built program's.
fn header(crc: i32) -> Vec<u8> {
    let mut bytes = vec![0; qc_progs::PROGS_HEADER_SIZE];
    bytes[..4].copy_from_slice(&6_i32.to_le_bytes());
    bytes[4..8].copy_from_slice(&crc.to_le_bytes());
    bytes
}

// spec PRJ-3.15: a server module whose files name no game takes its built program's, read when
// the project opens and again after a build changes it; a client module takes the first server
// module's, wherever it is listed; the project's mod is the one its file names
#[test]
fn a_built_programs_header_gives_its_modules_game() {
    let root = std::env::temp_dir().join(format!("qc-ide-built-game-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("build/fort")).unwrap();
    for (name, text) in [
        (
            "quakec.toml",
            "[project]\nmod = \"fort\"\n\n[[module]]\nkind = \"csqc\"\nsrc = \"cs.src\"\n\n\
             [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
        ),
        ("cs.src", "csprogs.dat\ncs.qc\n"),
        ("cs.qc", ""),
        ("progs.src", "progs.dat\na.qc\n"),
        ("a.qc", ""),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let program = root.join("build/fort/progs.dat");
    std::fs::write(&program, header(qc_progs::QW_PROGS_HEADER_CRC)).unwrap();
    let mut host = AnalysisHost::new(qc_project::FsLoader, Config::default());
    host.open(&root).unwrap();
    let games = |host: &mut AnalysisHost<qc_project::FsLoader>| {
        host.project_modules()
            .iter()
            .map(|module| module.profile.game())
            .collect::<Vec<_>>()
    };
    assert_eq!(host.project_mod(), Some("fort"));
    assert_eq!(games(&mut host), [qc_progs::Game::QuakeWorld; 2]);
    assert_eq!(host.game(), qc_progs::Game::QuakeWorld);
    // Nothing changed: the game stays.
    host.refresh_game().unwrap();
    assert_eq!(host.game(), qc_progs::Game::QuakeWorld);
    std::fs::write(&program, header(qc_progs::PROGS_HEADER_CRC)).unwrap();
    host.refresh_game().unwrap();
    assert_eq!(games(&mut host), [qc_progs::Game::Quake; 2]);
    assert_eq!(host.game(), qc_progs::Game::Quake);
    let _gone = std::fs::remove_dir_all(&root);
}

// spec PRJ-3.15, PRJ-2.21: a module's own game wins over the project's, and no built program's
// header changes a game the project file states
#[test]
fn a_modules_own_game_wins_over_the_projects_and_its_build() {
    let root = std::env::temp_dir().join(format!("qc-ide-module-game-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("build/fort")).unwrap();
    for (name, text) in [
        (
            "quakec.toml",
            "[project]\nmod = \"fort\"\ngame = \"quake\"\n\n\
             [[module]]\nname = \"nq\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
             [[module]]\nname = \"qw\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\ngame = \"quakeworld\"\n",
        ),
        ("progs.src", "progs.dat\na.qc\n"),
        ("a.qc", ""),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    std::fs::write(
        root.join("build/fort/qwprogs.dat"),
        header(qc_progs::PROGS_HEADER_CRC),
    )
    .unwrap();
    let mut host = AnalysisHost::new(qc_project::FsLoader, Config::default());
    host.open(&root).unwrap();
    let games = |host: &mut AnalysisHost<qc_project::FsLoader>| {
        host.project_modules()
            .iter()
            .map(|module| module.profile.game())
            .collect::<Vec<_>>()
    };
    let stated = [qc_progs::Game::Quake, qc_progs::Game::QuakeWorld];
    assert_eq!(games(&mut host), stated);
    host.refresh_game().unwrap();
    assert_eq!(games(&mut host), stated);
    let _gone = std::fs::remove_dir_all(&root);
}

// spec PRJ-3.15: each module says where its game comes from: written in quakec.toml, its files,
// its built program's header, or the first server module's; only the first is no guess
#[test]
fn each_module_says_where_its_game_comes_from() {
    use crate::GameSource;
    let manifest = "[[module]]\nname = \"nq\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
                    [[module]]\nname = \"qw\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                    output = \"qwprogs.dat\"\n\n\
                    [[module]]\nname = \"h2\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                    game = \"hexen2\"\n\n\
                    [[module]]\nname = \"cs\"\nkind = \"csqc\"\nsrc = \"progs.src\"\n";
    let mut host = host(&ProjectSpec {
        extra: &[("quakec.toml", manifest)],
        ..ProjectSpec::default()
    });
    let sources: Vec<(String, GameSource, bool)> = host
        .project_modules()
        .iter()
        .map(|m| (m.name.to_owned(), m.game_source, m.game_source.is_guess()))
        .collect();
    assert_eq!(
        sources,
        [
            ("nq".to_owned(), GameSource::Built, true),
            ("qw".to_owned(), GameSource::Files, true),
            ("h2".to_owned(), GameSource::Written, false),
            ("cs".to_owned(), GameSource::Server, true),
        ]
    );
    let listed: Vec<(&str, GameSource)> = host
        .module_games()
        .map(|(name, _, source)| (name, source))
        .collect();
    assert_eq!(
        listed,
        [
            ("nq", GameSource::Built),
            ("qw", GameSource::Files),
            ("h2", GameSource::Written),
            ("cs", GameSource::Server),
        ]
    );
    assert_eq!(host.project_default_module(), None);
}

// spec PRJ-2.22: the project's `default_module` is the module it plays when none is chosen
#[test]
fn the_host_reads_the_default_module() {
    let manifest = "[project]\ndefault_module = \"qw\"\n\n\
                    [[module]]\nname = \"nq\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
                    [[module]]\nname = \"qw\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let host = host(&ProjectSpec {
        extra: &[("quakec.toml", manifest)],
        ..ProjectSpec::default()
    });
    assert_eq!(host.project_default_module(), Some("qw"));
    assert_eq!(one("").project_default_module(), None);
}

// spec PRJ-2.23: the host writes a module's game into the editor's text of quakec.toml, and
// makes one for a bare project; with no project, or a module it lacks, it writes nothing
#[test]
fn the_host_states_a_modules_game() {
    use crate::StateGamesError;
    use qc_progs::Game;
    let quakeworld = [("progs".to_owned(), Game::QuakeWorld)];
    let mut bare = one("");
    let (file, text) = bare.stating_games(&quakeworld, None).unwrap();
    assert_eq!(file, path("quakec.toml"));
    assert!(text.contains("name = \"progs\""), "{text}");
    assert!(text.contains("game = \"quakeworld\""), "{text}");

    let manifest = "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let mut host = host(&ProjectSpec {
        extra: &[("quakec.toml", manifest)],
        ..ProjectSpec::default()
    });
    let edited = format!("# edited\n{manifest}");
    host.set_overlay(&path("quakec.toml"), edited.as_bytes())
        .unwrap();
    let (file, text) = host
        .stating_games(&[("ssqc".to_owned(), Game::Hexen2)], None)
        .unwrap();
    assert_eq!(file, path("quakec.toml"));
    assert_eq!(text, format!("{edited}game = \"hexen2\"\n"));
    let error = host.stating_games(&quakeworld, None).unwrap_err();
    assert!(matches!(error, StateGamesError::Games(_)), "{error:?}");

    let mut none = AnalysisHost::new(MemoryLoader::new(), Config::default());
    let error = none.stating_games(&quakeworld, None).unwrap_err();
    assert!(matches!(error, StateGamesError::NoProject), "{error:?}");
    assert_eq!(error.to_string(), "no project is open");
}

/// The dialects the open project's modules are read in.
fn dialects(host: &mut AnalysisHost<MemoryLoader>) -> Vec<qc_syntax::Dialect> {
    host.project_modules()
        .into_iter()
        .map(|module| module.dialect)
        .collect()
}

/// FTEQCC's QuakeC: a directive, punctuation and a keyword the vanilla dialect refuses.
const FTEQCC_SOURCE: &str = "#pragma noref 1\nfloat a, b;\n\
                             void() f = { local float i; for (i = 0; i < 3; i++) a = b ? a : b; };\n";

// spec PRJ-1.8: a project with no quakec.toml and no dialect given is read in FTEQCC's dialect
// when its sources have fewer errors in it, and in the vanilla dialect otherwise
#[test]
fn a_bare_project_is_read_in_the_dialect_its_sources_use() {
    use qc_project::Dialect;
    let mut fteqcc = one(FTEQCC_SOURCE);
    assert_eq!(fteqcc.guessed_dialect(), Some(Dialect::Fteqcc));
    assert_eq!(dialects(&mut fteqcc), [qc_syntax::Dialect::Fteqcc]);

    let mut vanilla = one("float a;\nvoid() f = { a = 1; };\n");
    assert_eq!(vanilla.guessed_dialect(), Some(Dialect::Vanilla));
    assert_eq!(dialects(&mut vanilla), [qc_syntax::Dialect::Vanilla]);

    // An error both dialects have is no reason to read it as FTEQCC's.
    let broken = one("float a\n");
    assert_eq!(broken.guessed_dialect(), Some(Dialect::Vanilla));
}

// spec PRJ-1.8: a dialect given, or a quakec.toml, is read as it says, with no guess
#[test]
fn a_dialect_given_is_not_guessed() {
    use qc_project::Dialect;
    let mut given = host(&ProjectSpec {
        files: &[("a.qc", FTEQCC_SOURCE)],
        dialect: Some(Dialect::Vanilla),
        ..ProjectSpec::default()
    });
    assert_eq!(given.guessed_dialect(), None);
    assert_eq!(dialects(&mut given), [qc_syntax::Dialect::Vanilla]);

    let mut manifest = host(&ProjectSpec {
        files: &[("a.qc", FTEQCC_SOURCE)],
        extra: &[(
            "quakec.toml",
            "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
        )],
        ..ProjectSpec::default()
    });
    assert_eq!(manifest.guessed_dialect(), None);
    assert_eq!(dialects(&mut manifest), [qc_syntax::Dialect::Vanilla]);

    // A project opened again with a quakec.toml the editor holds, then closed: read as it says,
    // then guessed, never with the vanilla dialect it was read in kept as a guess.
    let mut held = one(FTEQCC_SOURCE);
    held.set_overlay(
        &path("quakec.toml"),
        b"[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )
    .unwrap();
    held.open(&path("")).unwrap();
    assert_eq!(held.guessed_dialect(), None);
    assert_eq!(dialects(&mut held), [qc_syntax::Dialect::Vanilla]);
    held.remove_overlay(&path("quakec.toml")).unwrap();
    assert_eq!(held.guessed_dialect(), Some(Dialect::Fteqcc));
    assert_eq!(dialects(&mut held), [qc_syntax::Dialect::Fteqcc]);
}

// spec PRJ-1.9: a module read in the vanilla dialect whose files read better in FTEQCC's names
// FTEQCC's as the dialect it needs; one that reads as well in the vanilla dialect, or is read in
// another, names none
#[test]
fn a_vanilla_module_written_in_fteqcc_names_the_dialect_it_needs() {
    use qc_project::Dialect;
    let toml = [(
        "quakec.toml",
        "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )];
    let mut fteqcc = host(&ProjectSpec {
        files: &[("a.qc", FTEQCC_SOURCE)],
        extra: &toml,
        ..ProjectSpec::default()
    });
    assert_eq!(fteqcc.needed_dialect("ssqc"), Some(Dialect::Fteqcc));
    assert_eq!(fteqcc.needed_dialect("other"), None);

    let mut vanilla = host(&ProjectSpec {
        files: &[("a.qc", "float a\n")],
        extra: &toml,
        ..ProjectSpec::default()
    });
    assert_eq!(vanilla.needed_dialect("ssqc"), None);

    let mut stated = host(&ProjectSpec {
        files: &[("a.qc", FTEQCC_SOURCE)],
        extra: &[(
            "quakec.toml",
            "[project]\ndialect = \"fteqcc\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
        )],
        ..ProjectSpec::default()
    });
    assert_eq!(stated.needed_dialect("ssqc"), None);
}
