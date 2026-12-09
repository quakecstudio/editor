// SPDX-License-Identifier: GPL-3.0-or-later

//! What GMQCC's command line sets for its code generation's checks (GMQ-34.1), read as its
//! `options_parse` reads it; each case checked against the pinned GMQCC.

use crate::{CommandLine, DeadCodeFolding, GmqccCodegen, GmqccReport, LogicJumps};

/// What `args` set.
fn read(args: &[&str]) -> GmqccCodegen {
    GmqccCodegen::of(&CommandLine::new(args))
}

// spec GMQ-34.1: before any option both warnings are warnings, folding and logic jumps off;
// `-std=gmqcc` and `-std=default` make missing return values an error and turn short logic on
#[test]
fn the_standard_sets_the_defaults() {
    assert_eq!(read(&[]), GmqccCodegen::default());
    assert_eq!(read(&[]).missing_return_values, GmqccReport::Warning);
    assert_eq!(read(&[]).unreachable_code, GmqccReport::Warning);
    for standard in ["-std=gmqcc", "-std=default"] {
        let set = read(&[standard]);
        assert_eq!(set.missing_return_values, GmqccReport::Error, "{standard}");
        assert_eq!(set.unreachable_code, GmqccReport::Warning, "{standard}");
        assert_eq!(set.logic_jumps, LogicJumps::On, "{standard}");
    }
    let other = read(&["-std=gmqcc", "-std=fteqcc"]);
    assert_eq!(other.missing_return_values, GmqccReport::Error);
    assert_eq!(read(&["-std=fteqcc"]).logic_jumps, LogicJumps::Off);
    assert_eq!(
        read(&["-std=nothing"]).missing_return_values,
        GmqccReport::Warning
    );
}

// spec GMQ-34.1: the `-W` options, in order, each in any case with `-` or `_`
#[test]
fn warning_options_turn_each_warning_on_off_and_to_an_error() {
    let missing = |args: &[&str]| read(args).missing_return_values;
    let unreachable = |args: &[&str]| read(args).unreachable_code;
    assert_eq!(missing(&["-std=gmqcc", "-Wno-error"]), GmqccReport::Warning);
    assert_eq!(
        missing(&["-std=gmqcc", "-Wno-error-all"]),
        GmqccReport::Warning
    );
    assert_eq!(missing(&["-Werror"]), GmqccReport::Error);
    assert_eq!(unreachable(&["-Werror-all"]), GmqccReport::Error);
    assert_eq!(
        missing(&["-Werror", "-Wno-error-missing-return-values"]),
        GmqccReport::Warning
    );
    assert_eq!(
        unreachable(&["-WERROR_UNREACHABLE_CODE"]),
        GmqccReport::Error
    );
    assert_eq!(
        unreachable(&["-Werror-unreachable-code"]),
        GmqccReport::Error
    );
    assert_eq!(missing(&["-Werror-unreachable-code"]), GmqccReport::Warning);
    assert_eq!(missing(&["-Wno-missing-return-values"]), GmqccReport::Off);
    assert_eq!(unreachable(&["-Wno-unreachable-code"]), GmqccReport::Off);
    assert_eq!(missing(&["-Wnone"]), GmqccReport::Off);
    assert_eq!(unreachable(&["-Wnone", "-Wall"]), GmqccReport::Warning);
    assert_eq!(
        missing(&["-Wnone", "-Wmissing-return-values"]),
        GmqccReport::Warning
    );
    assert_eq!(
        missing(&["-Wno-missing-return-values", "-Werror"]),
        GmqccReport::Off
    );
    assert_eq!(missing(&["-Wunknown-name"]), GmqccReport::Warning);
}

// spec GMQ-34.1: `-fno-bail-on-werror` reports an error and goes on, `-fbail-on-werror` stops
// again
#[test]
fn bailing_decides_whether_an_error_stops() {
    let missing = |args: &[&str]| read(args).missing_return_values;
    assert_eq!(
        missing(&["-std=gmqcc", "-fno-bail-on-werror"]),
        GmqccReport::Werror
    );
    let again = ["-std=gmqcc", "-fno-bail-on-werror", "-fbail-on-werror"];
    assert_eq!(missing(&again), GmqccReport::Error);
    assert_eq!(missing(&["-fno-bail-on-werror"]), GmqccReport::Warning);
}

// spec GMQ-34.4: `-fshort-logic` and `-fperl-logic` turn logic jumps on, `-fno-` each off
#[test]
fn logic_flags_set_logic_jumps() {
    let jumps = |args: &[&str]| read(args).logic_jumps;
    assert_eq!(jumps(&["-fshort-logic"]), LogicJumps::On);
    assert_eq!(jumps(&["-fperl-logic"]), LogicJumps::On);
    assert_eq!(jumps(&["-std=gmqcc", "-fno-short-logic"]), LogicJumps::Off);
    assert_eq!(
        jumps(&["-std=gmqcc", "-fno-short-logic", "-fperl-logic"]),
        LogicJumps::On
    );
    assert_eq!(jumps(&["-fperl-logic", "-fno-perl-logic"]), LogicJumps::Off);
}

// spec GMQ-34.3: a level of 2 and above, its low 32 bits, `all` and `const-fold-dce` turn folding
// on; a lower level and `no-const-fold-dce` off; the value is the rest of `-O` or the next
// argument
#[test]
fn optimization_options_set_folding() {
    let folding = |args: &[&str]| read(args).dead_code_folding;
    assert_eq!(folding(&["-O1"]), DeadCodeFolding::Off);
    assert_eq!(folding(&["-O2"]), DeadCodeFolding::On);
    assert_eq!(folding(&["-O", "3"]), DeadCodeFolding::On);
    assert_eq!(folding(&["-O12x"]), DeadCodeFolding::On);
    assert_eq!(folding(&["-O3", "-O0"]), DeadCodeFolding::Off);
    assert_eq!(folding(&["-Oall"]), DeadCodeFolding::On);
    assert_eq!(folding(&["-Oconst-fold-dce"]), DeadCodeFolding::On);
    assert_eq!(
        folding(&["-O2", "-Ono-const-fold-dce"]),
        DeadCodeFolding::Off
    );
    assert_eq!(folding(&["-O2", "-Opeephole"]), DeadCodeFolding::On);
    assert_eq!(folding(&["-O4294967296"]), DeadCodeFolding::Off);
    assert_eq!(folding(&["-O4294967298"]), DeadCodeFolding::On);
    assert_eq!(folding(&["-O99999999999999999999"]), DeadCodeFolding::On);
    assert_eq!(folding(&["-O"]), DeadCodeFolding::Off);
}
