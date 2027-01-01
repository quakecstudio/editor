// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{Access, Cvars, wildcmp};

/// The names of the settings that `cvarreset` changes for `pattern`, each with its text.
fn resets(cvars: &Cvars, pattern: &str) -> Vec<(String, String)> {
    cvars.resets(pattern.as_bytes())
}

fn pair(name: &str, text: &str) -> (String, String) {
    (name.to_owned(), text.to_owned())
}

// spec FTEBI-53.4: a setting that has changed goes back to its first text, and one that has not,
// or whose name does not fit, is left alone.
#[test]
fn a_changed_setting_goes_back() {
    let mut cvars = Cvars::default();
    cvars.create("one", "1");
    cvars.create("two", "2");
    assert_eq!(resets(&cvars, "*"), []);
    assert!(cvars.set("one", "5"));
    assert_eq!(resets(&cvars, "*"), [pair("one", "1")]);
    assert_eq!(resets(&cvars, "two"), []);
}

// spec FTEBI-53.4: `cl_warncmd` and `fs_game` never go back.
#[test]
fn two_settings_never_go_back() {
    let mut cvars = Cvars::default();
    for name in ["cl_warncmd", "fs_game"] {
        cvars.create(name, "1");
        assert!(cvars.set(name, "2"));
        assert_eq!(resets(&cvars, name), [], "{name}");
    }
}

// spec FTEBI-53.4: locking makes the text of now the one to go back to, and purging the engine's,
// which a setting of the game's own has none of.
#[test]
fn the_text_to_go_back_to_is_locked_and_purged() {
    let mut cvars = Cvars::default();
    cvars.create("engines", "1");
    assert!(cvars.create_for_game("mods", "1", Access::Open));
    for name in ["engines", "mods"] {
        assert!(cvars.set(name, "2"));
    }
    cvars.lock_defaults();
    assert_eq!(resets(&cvars, "*"), []);
    for name in ["engines", "mods"] {
        assert!(cvars.set(name, "3"));
    }
    assert_eq!(
        resets(&cvars, "*"),
        [pair("engines", "2"), pair("mods", "2")]
    );
    cvars.purge_defaults();
    assert_eq!(
        resets(&cvars, "*"),
        [pair("engines", "1"), pair("mods", "2")]
    );
}

// spec FTEBI-53.11: the console makes a setting once, and `seta` saves a name once.
#[test]
fn the_console_makes_and_saves_settings() {
    let mut cvars = Cvars::default();
    assert!(cvars.create_for_game("mine", "1", Access::Open));
    assert!(!cvars.create_for_game("mine", "2", Access::Open));
    assert_eq!(cvars.text("mine"), Some("1"));
    assert!(cvars.saved().is_empty());
    for name in ["mine", "other", "mine"] {
        cvars.save(name);
    }
    assert_eq!(cvars.saved(), ["mine", "other"]);
}

// spec QW-9.4: making a serverinfo setting sets it, so its text is in the info string.
#[test]
fn a_server_info_setting_is_set_as_it_is_made() {
    let mut cvars = Cvars::default();
    cvars.create_server_info("hostname", "mine");
    assert_eq!(cvars.text("hostname"), Some("mine"));
    assert_eq!(cvars.sets("hostname").unwrap(), 1);
}

// spec FTEBI-53.4: `?` is one character and `*` any number of them, up to a slash, in any case.
#[test]
fn names_fit_patterns() {
    for (pattern, name) in [
        ("sv_gravity", "sv_gravity"),
        ("SV_Gravity", "sv_gravity"),
        ("sv_*", "sv_gravity"),
        ("*gravity", "sv_gravity"),
        ("s*y", "sv_gravity"),
        ("*v*v*", "sv_gravity"),
        ("sv?gravity", "sv_gravity"),
        ("sv_gravity**", "sv_gravity"),
        ("*", ""),
        ("", ""),
        ("a*/b", "abc/b"),
        ("a*\\b", "abc\\b"),
    ] {
        assert!(wildcmp(pattern.as_bytes(), name.as_bytes()), "{pattern}");
    }
    for (pattern, name) in [
        ("sv_gravit", "sv_gravity"),
        ("sv_gravity?", "sv_gravity"),
        ("sv_gravityx", "sv_gravity"),
        ("cl_*", "sv_gravity"),
        ("s*x", "sv_gravity"),
        ("", "sv_gravity"),
        ("a*b", "a/b"),
        ("a*b", "a\\b"),
        ("*", "a/b"),
    ] {
        assert!(!wildcmp(pattern.as_bytes(), name.as_bytes()), "{pattern}");
    }
}
