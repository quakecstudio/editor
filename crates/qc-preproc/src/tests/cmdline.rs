// SPDX-License-Identifier: GPL-3.0-or-later

//! What FTEQCC's command line says against no file, "cmdline" (FTEF-14.89 to FTEF-14.92): each
//! expected message is the pinned FTEQCC's (`fteqcc -Tid -srcfile progs.src OPTIONS`) for the
//! same options, in its order.

use crate::{Code, CommandLine, CommandLineMessage, FTEQCC_HELP, Limits, Verbosity};

/// The command line's messages, each its code and text.
fn messages(args: &[&str]) -> Vec<(Code, String)> {
    CommandLine::new(args)
        .messages()
        .into_iter()
        .map(|CommandLineMessage { code, message }| (code, message))
        .collect()
}

/// The texts of `args`' messages, which are all `W0117`.
fn bad_params(args: &[&str]) -> Vec<String> {
    let found = messages(args);
    assert!(
        found.iter().all(|(code, _)| *code == Code::W0117),
        "{found:?}"
    );
    found.into_iter().map(|(_, text)| text).collect()
}

// spec FTEF-14.89: an option FTEQCC does not take is a warning with no name, in the order of the
// options: an unknown optimisation, keyword, std, flag, target or warning, an experimental or
// unsupported argument and an unknown argument
#[test]
fn each_unknown_option_is_a_warning_in_order() {
    assert_eq!(
        bad_params(&["-Obogus", "-E", "-bspmodels", "-pak2", "-qc"]),
        [
            "Unrecognised optimisation parameter (-Obogus)",
            "Argument -E is experimental",
            "Argument -bspmodels is not supported",
            "Argument -pak2 is not supported",
            "Argument -qc is experimental",
        ]
    );
    assert_eq!(
        bad_params(&["-Kbogus", "-Kno-bogus", "-Knot"]),
        [
            "Unrecognised keyword parameter (-Kbogus)",
            "Unrecognised keyword parameter (-Kno-bogus)",
            "Unrecognised keyword parameter (-Knot)",
        ]
    );
    assert_eq!(
        bad_params(&[
            "-std=zz",
            "-Fbogus",
            "-Tbogus",
            "-Wbogus",
            "-Werror-bogus",
            "-Wno-bogus"
        ]),
        [
            "Unrecognised std parameter (-std=zz)",
            "Unrecognised flag parameter (-Fbogus)",
            "Unrecognised target parameter (-Tbogus)",
            "Unrecognised warning parameter (-Wbogus)",
            "Unrecognised warning parameter (-Werror-bogus)",
            "Unrecognised warning parameter (-Wno-bogus)",
        ]
    );
    assert_eq!(
        bad_params(&["-bogus", "--HELP"]),
        [
            "Unrecognised parameter (-bogus)",
            "Unrecognised parameter (--HELP)"
        ]
    );
}

// spec FTEF-14.89: the options FTEQCC takes give nothing: a level, a known optimisation, a flag,
// a keyword, a target, a std and the warning switches
#[test]
fn known_options_give_nothing() {
    let none: [&[&str]; 10] = [
        &["-O2", "-OF", "-Ono-f", "-Ooverlap-locals"],
        &["-Kno-asm", "-Kstate"],
        &["-Fsubscope", "-Fno-lno", "-Fshort-logic"],
        &["-Tfte", "-Tparse"],
        &["-std=fteqcc", "-std=hcc"],
        &["-Wall", "-Wno-mundane", "-Werror", "-Wextra", "-Wnone"],
        &[
            "-src",
            "dir",
            "-srcfile",
            "progs.src",
            "-o",
            "out.dat",
            "-ofile.dat",
        ],
        &["-v", "-progdefs", "-stdout", "--version", "-max_regs", "64"],
        &["-state-fps=15", "-STATE-FPS=3"],
        &[],
    ];
    for args in none {
        assert_eq!(messages(args), [], "{args:?}");
    }
}

// spec FTEF-14.89: a `-max_` option at the end of the line is "Missing value for OPTION arg"
#[test]
fn a_limit_without_its_value_is_a_warning() {
    assert_eq!(
        bad_params(&["-max_regs"]),
        ["Missing value for -max_regs arg"]
    );
    assert_eq!(messages(&["-max_regs", "-Fbogus"]), []);
}

// spec FTEF-14.89: `-Flno` with `filenames` on, from `-O1` up or `-Ofilenames`, turns it off and
// says so once; with it off it says nothing
#[test]
fn flno_disables_filenames_once() {
    let disabling = "Disabling -Ofilenames to satisfy -flno request";
    assert_eq!(bad_params(&["-O1", "-Flno", "-Fno-lno"]), [disabling]);
    assert_eq!(bad_params(&["-Fno-lno", "-O3"]), [disabling]);
    assert_eq!(bad_params(&["-O3", "-Flno", "-Flno"]), [disabling]);
    assert_eq!(bad_params(&["-Ofilenames", "-Flno"]), [disabling]);
    assert_eq!(messages(&["-O0", "-Flno"]), []);
    assert_eq!(messages(&["-Flno"]), []);
    assert_eq!(messages(&["-O2", "-Ono-filenames", "-Flno"]), []);
}

// spec FTEF-14.89: `-Werror` turns warnings into errors only after every option is read, so the
// command line's own stay warnings, before it or after it
#[test]
fn werror_leaves_the_command_lines_warnings() {
    assert_eq!(
        bad_params(&["-Fbogus", "-Werror", "-Fbogus2"]),
        [
            "Unrecognised flag parameter (-Fbogus)",
            "Unrecognised flag parameter (-Fbogus2)"
        ]
    );
}

// spec FTEF-14.90: a `-D` of a macro defined before with another body warns Q207, `FTEQCC` and
// `__FTEQCC__` among them, once for each change; the same body again says nothing
#[test]
fn a_define_given_again_with_another_body_warns() {
    let duplicate = |name: &str| {
        (
            Code::W0207,
            format!("Duplicate definition for Precompiler constant {name}"),
        )
    };
    assert_eq!(
        messages(&["-DA=1", "-DA=2", "-DA=2", "-DFTEQCC=1", "-DB", "-DB"]),
        [duplicate("A"), duplicate("FTEQCC")]
    );
    assert_eq!(messages(&["-D__FTEQCC__"]), []);
    assert_eq!(messages(&["-Dfteqcc=1"]), []);
}

// spec FTEF-14.90: a `-W` option before a `-D` sets how its warning is given: `-Wno-mundane`
// ignores Q207
#[test]
fn a_warning_option_before_a_define_applies_to_it() {
    assert_eq!(messages(&["-Wno-mundane", "-DFTEQCC=1"]), []);
    assert_eq!(
        messages(&["-DFTEQCC=1", "-Wno-mundane"]),
        [(
            Code::W0207,
            "Duplicate definition for Precompiler constant FTEQCC".to_owned()
        )]
    );
}

// spec FTEF-14.90: a `-D` name that is empty or 64 bytes or longer is the error "Compiler
// constant name length is too long or short"; 63 bytes is defined
#[test]
fn a_define_name_must_be_1_to_63_bytes() {
    let error = (
        Code::E0121,
        "Compiler constant name length is too long or short".to_owned(),
    );
    assert_eq!(messages(&["-D=1"]), std::slice::from_ref(&error));
    assert_eq!(messages(&[&format!("-D{}=1", "A".repeat(64))]), [error]);
    assert_eq!(messages(&[&format!("-D{}=1", "A".repeat(63))]), []);
}

// spec FTEF-14.90: each `-D` is a define, its name before the first `=` and its body after it,
// empty without one
#[test]
fn each_define_is_read_in_order() {
    let line = CommandLine::new(&["-DA=1=2", "-DB", "-Fx", "-DC="]);
    let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect()
    };
    assert_eq!(line.defines(), pairs(&[("A", "1=2"), ("B", ""), ("C", "")]));
    assert_eq!(CommandLine::new(&["-src", "-DX"]).defines(), pairs(&[]));
}

// spec FTEF-14.91: each `-IDIR` is an include directory, a bare `-I` the next argument, or none at
// the end of the line; a value of an option that takes one is no `-I`
#[test]
fn each_include_dir_is_read_in_order() {
    let dirs = |args: &[&str]| -> Vec<String> {
        CommandLine::new(args)
            .include_dirs()
            .into_iter()
            .map(|d| String::from_utf8(d).unwrap_or_default())
            .collect()
    };
    assert_eq!(dirs(&["-Ia", "-I", "b", "-Fx", "-Ic"]), ["a", "b", "c"]);
    assert_eq!(dirs(&["-I"]), [""]);
    assert_eq!(dirs(&["-srcfile", "-Ix"]), Vec::<String>::new());
}

// spec FTEF-14.91: a ninth `-I` directory and each after it is "Too many include dirs", and one
// that with its `/` has 2048 bytes or more is "Include path too long."; 2046 bytes fit
#[test]
fn an_include_dir_that_does_not_fit_warns() {
    let too_many = "Too many include dirs. Ignoring and hoping the stars align.";
    let nine: Vec<String> = ('a'..='j').map(|c| format!("-I{c}")).collect();
    assert_eq!(
        bad_params(&nine.iter().map(String::as_str).collect::<Vec<_>>()),
        [too_many, too_many]
    );
    let long = |n: usize| format!("-I{}", "d".repeat(n));
    assert_eq!(bad_params(&[&long(2047)]), ["Include path too long."]);
    assert_eq!(messages(&[&long(2046)]), []);
    assert_eq!(messages(&["-I"]), []);
    assert_eq!(messages(&["-I", "x"]), []);
}

// spec FTEF-14.92: `/?`, `?`, `-?`, `-help` or `--help`, in any case, asks for the help, which
// starts "Compile args:"
#[test]
fn the_help_is_asked_for_in_any_case() {
    for ask in ["/?", "?", "-?", "-help", "--help", "--HELP", "-Help"] {
        assert!(CommandLine::new(&["-Fx", ask]).asks_for_help(), "{ask}");
    }
    assert!(!CommandLine::new(&["-h", "help", "-??"]).asks_for_help());
    assert!(FTEQCC_HELP.starts_with("Compile args:\n -src <DIRECTORY> :"));
    assert!(FTEQCC_HELP.ends_with("qcc(vanilla), hcc(hexen2), C, qccx, reacc(for nehahra)\n"));
}

// spec FTEF-21.46: `-v` raises `verbose`, the first `-o` lowers it, `-Fverbose` and `-Kverbose`
// set it to 1 and `-Fno-verbose` and `-std=` to 0, in order, as the pinned FTEQCC prints its
// statistics for each of these command lines or not
#[test]
fn the_options_set_verbose() {
    let level = |args: &[&str]| CommandLine::new(args).verbosity();
    let standard = |args: &[&str]| level(args).is_standard();
    assert_eq!(level(&[]), Verbosity::PROGRESS);
    assert_eq!(level(&["-v"]), Verbosity::STANDARD);
    assert!(!standard(&["-v", "-o", "progs.dat"]));
    assert!(standard(&["-v", "-v", "-o", "progs.dat"]));
    assert!(standard(&["-Fverbose"]));
    assert!(standard(&["-Kverbose"]));
    assert!(!standard(&["-v", "-Fno-verbose"]));
    assert!(!standard(&["-v", "-std=fteqcc"]));
    assert!(standard(&["-v", "-oprogs.dat", "-o", "progs.dat", "-v"]));
    assert!(standard(&["-Fverbose", "-v", "-o", "x"]));
    assert_eq!(level(&["-o", "x"]), Verbosity::PROGRESS.less());
    assert_eq!(level(&["-v", "-v"]), Verbosity::STANDARD.more());
}

// spec FTEF-21.46: the table limits are FTEQCC's defaults, or each `-max_` option's value, in
// any case, no less than its least
#[test]
fn the_options_set_the_limits() {
    let defaults = CommandLine::new::<&str>(&[]).limits();
    assert_eq!(
        defaults,
        Limits {
            regs: 1 << 21,
            strings: 1 << 21,
            globals: 1 << 17,
            fields: 1 << 13,
            statements: 1 << 20,
            functions: 1 << 15,
        }
    );
    let set = CommandLine::new(&[
        "-max_strings",
        "50",
        "-MAX_FIELDS",
        "7",
        "-max_regs",
        "1000",
        "-max_globals",
        "1",
        "-max_statements",
        "0",
        "-max_functions",
        "9",
    ])
    .limits();
    assert_eq!(
        set,
        Limits {
            regs: 1000,
            strings: 100,
            globals: 64,
            fields: 7,
            statements: 1,
            functions: 9,
        }
    );
    assert_eq!(CommandLine::new(&["-max_fields", "-3"]).limits().fields, 0);
    assert_eq!(CommandLine::new(&["-max_fields"]).limits(), defaults);
}
