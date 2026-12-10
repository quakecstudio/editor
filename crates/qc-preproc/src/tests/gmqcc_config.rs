// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQCC's settings file (GMQ-35), read as `opts_ini_init` reads it; each case checked against
//! the pinned GMQCC.

use crate::{GmqccConfig, GmqccConfigMessage};

/// `text` read as `gmqcc.ini`, with `files` the others it may include.
fn read_with(text: &str, files: &[(&str, &str)]) -> GmqccConfig {
    let mut open = |name: &str| {
        files
            .iter()
            .find(|&&(file, _)| file == name)
            .map(|&(_, text)| text.as_bytes().to_vec())
    };
    GmqccConfig::read("gmqcc.ini", text.as_bytes(), &mut open)
}

/// `text` read as `gmqcc.ini`, which includes nothing.
fn read(text: &str) -> GmqccConfig {
    read_with(text, &[])
}

/// GMQCC's message of `file` at `line`, saying `text`.
fn message(file: &str, line: usize, text: &str) -> Option<GmqccConfigMessage> {
    Some(GmqccConfigMessage {
        file: file.to_owned(),
        line,
        text: text.to_owned(),
    })
}

// spec GMQ-35.1: with no `-config=FILE`, GMQCC reads `gmqcc.ini`, else `gmqcc.cfg`; the last
// `-config=FILE` names the file instead
#[test]
fn the_file_is_named_by_the_last_config_option() {
    assert_eq!(GmqccConfig::file_of(&[]), ["gmqcc.ini", "gmqcc.cfg"]);
    let options = ["-config=a.ini".to_owned(), "-config=b.ini".to_owned()];
    assert_eq!(GmqccConfig::file_of(&options), ["b.ini"]);
    let long = ["--config=a.ini".to_owned()];
    assert_eq!(GmqccConfig::file_of(&long), ["gmqcc.ini", "gmqcc.cfg"]);
}

// spec GMQ-35.2: each section's setting is the option that sets it: `[flags]` a `-f`,
// `[warnings]` a `-W`, `[errors]` a `-Werror-`, `[optimizations]` an `-O`; `true`, or a number
// that is not 0, sets it on, and anything else off
#[test]
fn each_setting_is_the_option_that_makes_it() {
    let config = read(
        "[flags]\nSHORT_LOGIC = true\n[warnings]\nMISSING_RETURN_VALUES = false\n\
         [errors]\nUNREACHABLE_CODE = 1\n[optimizations]\nCONST_FOLD_DCE = 0\n",
    );
    assert_eq!(
        config.options,
        [
            "-fshort-logic",
            "-Wno-missing-return-values",
            "-Werror-unreachable-code",
            "-Ono-const-fold-dce",
        ]
    );
    let numbers = read(
        "[warnings]\nMISSING_RETURN_VALUES = 2 ; x\nCPP = -7\nDEBUG = no\nUTF8 = 00\n\
         [errors]\nMISSING_RETURN_VALUES = -0\n",
    );
    assert_eq!(
        numbers.options,
        [
            "-Wmissing-return-values",
            "-Wcpp",
            "-Wno-debug",
            "-Wno-error-missing-return-values",
        ]
    );
    let colon = read("[warnings]\nMISSING_RETURN_VALUES : 0\n");
    assert_eq!(colon.options, ["-Wno-missing-return-values"]);
}

// spec GMQ-35.3: the message names the first line with a setting or a problem and says what
// the last setting's problem was, nothing when it had none; a file of neither has none
#[test]
fn the_message_names_the_first_line_and_the_last_problem() {
    let ok = read("[warnings]\nMISSING_RETURN_VALUES = false\n");
    assert_eq!(ok.message, message("gmqcc.ini", 2, ""));
    let bogus = read("[warnings]\nmissing_return_values = false\nBOGUS = 1\n[nope]\n");
    assert_eq!(
        bogus.message,
        message(
            "gmqcc.ini",
            2,
            "invalid_variable `BOGUS` in section: `warnings`"
        )
    );
    assert_eq!(bogus.options, Vec::<String>::new());
    let errors = read("[errors]\nBOGUS = 1\n");
    assert_eq!(
        errors.message,
        message("gmqcc.ini", 2, "invalid_section `errors`")
    );
    let other = read("[other]\nX = 1\n");
    assert_eq!(
        other.message,
        message("gmqcc.ini", 2, "invalid_section `other`")
    );
    let line = read("\n\nnonsense\n[warnings]\nMISSING_RETURN_VALUES=no\n");
    assert_eq!(line.message, message("gmqcc.ini", 3, ""));
    let semicolon = read("[warnings]\nUTF8;x = 1\n");
    assert_eq!(
        semicolon.message,
        message(
            "gmqcc.ini",
            2,
            "invalid_variable `UTF8;x` in section: `warnings`"
        )
    );
    let spaced = read("[warnings]\nUTF8 x = 1\n");
    assert_eq!(
        spaced.message,
        message(
            "gmqcc.ini",
            2,
            "invalid_variable `UTF8 x` in section: `warnings`"
        )
    );
    let comment = read("[warnings]\nUTF8 ;x = 1\n");
    assert_eq!(comment.message, message("gmqcc.ini", 2, ""));
    let open = read("[foo\n[warnings]\nUNREACHABLE_CODE = 1\n");
    assert_eq!(open.message, message("gmqcc.ini", 1, ""));
    assert_eq!(open.options, ["-Wunreachable-code"]);
    for none in [
        "",
        "; comment\n# comment\n\n",
        "[warnings]\n",
        "\u{feff}[flags]\n",
    ] {
        assert_eq!(read(none), GmqccConfig::default(), "{none:?}");
    }
}

// spec GMQ-35.4: an `[includes]` section's line names a file read as the first is, its settings
// in their place; the message names the last file opened, and says one could not be opened, or
// what the included file's last setting said, or "expected something" of one with a problem and
// no setting
#[test]
fn an_include_is_read_in_its_place() {
    let inc = ("inc.cfg", "[warnings]\nMISSING_RETURN_VALUES : 0\n");
    let config = read_with("; c\n# c\n[includes]\ninc.cfg\n[flags]\nUTF8 = 1\n", &[inc]);
    assert_eq!(config.options, ["-Wno-missing-return-values", "-futf8"]);
    assert_eq!(config.message, message("inc.cfg", 4, ""));
    let missing = read("[includes]\nnope.cfg\n");
    assert_eq!(
        missing.message,
        message(
            "gmqcc.ini",
            2,
            "failed to open file `nope.cfg' for inclusion"
        )
    );
    let bad = read_with("[includes]\nbad.cfg\n", &[("bad.cfg", "nonsense\n")]);
    assert_eq!(bad.message, message("bad.cfg", 2, "expected something"));
    let empty = read_with("[includes]\nempty.cfg\n", &[("empty.cfg", "")]);
    assert_eq!(empty.message, message("empty.cfg", 2, ""));
    let only = read("nonsense\n");
    assert_eq!(only.message, message("gmqcc.ini", 1, ""));
    let assigned = read("[includes]\nnope.cfg = 1\n");
    assert_eq!(
        assigned.message,
        message("gmqcc.ini", 2, "failed to open file `1' for inclusion")
    );
}

// spec GMQ-35.5: a file that includes one being read reads nothing more of it
#[test]
fn an_include_of_a_file_being_read_reads_nothing() {
    let looped = ("a.cfg", "[includes]\ngmqcc.ini\n[flags]\nLNO = 1\n");
    let config = read_with("[includes]\na.cfg\n", &[looped]);
    assert_eq!(config.options, ["-flno"]);
    assert_eq!(config.message, message("a.cfg", 2, ""));
}
