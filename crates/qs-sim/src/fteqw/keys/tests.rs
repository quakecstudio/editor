// SPDX-License-Identifier: GPL-3.0-or-later

//! The names of FTEQW's keys, and what they run.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{
    BindReply, BindSlot, KEYS, KeyBinds, KeyNumber, Modifiers, NAMES, PROGRAM_KEYS, Press, Slots,
};

const F1: KeyNumber = KeyNumber(145);
const RIGHT_WINDOWS: KeyNumber = KeyNumber(275);
const GAMEPAD_A: KeyNumber = KeyNumber(233);

fn key(name: &str) -> KeyNumber {
    KeyNumber::named(name.as_bytes()).unwrap().0
}

/// The keys as these lines of a console leave them.
fn bound(lines: &[&str]) -> KeyBinds {
    let mut keys = KeyBinds::default();
    for line in lines {
        assert_eq!(keys.bind(line.as_bytes(), |_| None), BindReply::Nothing);
    }
    keys
}

fn runs(keys: &mut KeyBinds, key: KeyNumber) -> String {
    let press = keys.press(key);
    String::from_utf8(keys.run(key, press)).unwrap()
}

fn releases(keys: &mut KeyBinds, key: KeyNumber) -> String {
    keys.let_go(key);
    String::from_utf8(keys.release(key)).unwrap()
}

// spec CSM-23.1: a program's number for a key and FTE's own each lead back to the other, a
// character is itself, and a key that only one of the two has is told by its negative
#[test]
fn a_key_has_a_number_for_programs() {
    for number in 0..KEYS {
        let ours = KeyNumber(number);
        assert_eq!(KeyNumber::from_program(ours.for_program()), ours);
    }
    for (programs, ours, count) in PROGRAM_KEYS {
        assert_eq!(KeyNumber::from_program(programs), KeyNumber(ours));
        let last = count - 1;
        assert_eq!(KeyNumber(ours + last).for_program(), programs + last);
    }
    assert_eq!(key("UPARROW").for_program(), 128);
    assert_eq!(key("MOUSE1").for_program(), 512);
    assert_eq!(key("a").for_program(), 97);
    assert_eq!(KeyNumber::RIGHT_SHIFT.for_program(), -282);
    assert_eq!(KeyNumber::from_program(-1), KeyNumber(-1));
    assert_eq!(KeyNumber::from_program(5000), KeyNumber(-5000));
}

// spec CSM-23.2: a key is named by its character, its name or its number, with what is held
// before it
#[test]
fn a_key_is_found_by_its_name() {
    let named = |name: &str| KeyNumber::named(name.as_bytes());
    let all = |number| Some((KeyNumber(number), Slots::All));
    let held = |number, held| Some((KeyNumber(number), Slots::One(BindSlot::held(held))));
    assert_eq!(named("A"), all(97));
    assert_eq!(named("f1"), all(145));
    assert_eq!(named("K_F1"), all(145));
    assert_eq!(named("65"), all(97));
    assert_eq!(named("+"), all(43));
    assert_eq!(named("ctrl+a"), held(97, Modifiers::CTRL));
    assert_eq!(
        named("Shift ALT+x"),
        held(120, Modifiers::SHIFT.with(Modifiers::ALT))
    );
    // Nothing is left for the key, so this is the name of a key itself.
    assert_eq!(named("shift"), all(138));
    for wrong in ["", "shift+", "std_a", "nokey", "00", "-5", "\u{e9}"] {
        assert_eq!(named(wrong), None, "{wrong}");
    }
}

// spec CSM-23.2: every name leads to its key, and a key is shown by its first name
#[test]
fn a_key_is_shown_by_its_name() {
    for (name, _) in NAMES {
        let first = NAMES.iter().find(|(known, _)| *known == name).unwrap();
        assert_eq!(key(name), KeyNumber(first.1));
        let shown = key(name).name(BindSlot::default());
        assert_eq!(key(&shown), key(name), "{shown}");
    }
    let shown = |number, held| KeyNumber(number).name(BindSlot::held(held));
    assert_eq!(shown(97, Modifiers::NONE), "a");
    assert_eq!(shown(5, Modifiers::NONE), "05");
    assert_eq!(shown(60, Modifiers::SHIFT), "Shift+<");
    assert_eq!(shown(-3, Modifiers::SHIFT), "<KEY NOT FOUND>");
    let both = Modifiers::CTRL.with(Modifiers::ALT);
    assert_eq!(shown(145, both), "Ctrl+Alt+F1");
    assert_eq!(shown(145, both.with(Modifiers::SHIFT)), "Ctrl+Alt+Shift+F1");
    // A key in a map of keys is shown without it.
    let slot = BindSlot::of_map(2).unwrap();
    assert_eq!(F1.name(slot), "F1");
}

// spec CSM-23.3: a command is for every way to hold the modifiers, or for one, and taking it away
// takes it from the maps too
#[test]
fn a_key_has_a_command_for_each_modifier() {
    let mut keys = bound(&["bind x jump", "bind ctrl+x kill", "in_bind 2 x wave"]);
    let x = key("x");
    let of = |keys: &KeyBinds, slot| keys.command(x, slot).map(<[u8]>::to_vec);
    let held = BindSlot::held;
    assert_eq!(of(&keys, held(Modifiers::SHIFT)).unwrap(), b"jump");
    assert_eq!(of(&keys, held(Modifiers::CTRL)).unwrap(), b"kill");
    let map = BindSlot::of_map(2).unwrap();
    assert_eq!(of(&keys, map).unwrap(), b"wave");
    assert_eq!(of(&keys, BindSlot::of_map(1).unwrap()), None);
    assert_eq!(keys.unbind(b"unbind shift+x"), BindReply::Nothing);
    assert_eq!(of(&keys, held(Modifiers::SHIFT)), None);
    assert!(of(&keys, map).is_some());
    assert_eq!(keys.unbind(b"unbind x"), BindReply::Nothing);
    assert_eq!(keys, KeyBinds::default());
    // No key has these numbers.
    for number in [-1, KEYS] {
        keys.set(KeyNumber(number), Slots::All, Some(b"jump"));
    }
    assert_eq!(keys, KeyBinds::default());
}

// spec CSM-23.4: the first of the two chosen maps that has a command for the key is taken
#[test]
fn a_map_of_keys_can_be_chosen() {
    let mut keys = bound(&["bind x jump", "in_bind 1 x wave", "in_bind 8 x duck"]);
    let x = key("x");
    assert_eq!(keys.maps(), [0, 0]);
    assert_eq!(keys.chosen_command(x).unwrap(), b"jump");
    keys.choose_maps([3, 8]);
    assert_eq!(keys.maps(), [3, 8]);
    assert_eq!(keys.chosen_command(x).unwrap(), b"duck");
    assert_eq!(runs(&mut keys, x), "duck\n");
    keys.choose_maps([9, -1]);
    assert_eq!(keys.maps(), [0, 0]);
}

// spec CSM-23.5: the keys of a command are those whose command starts with all of it, and a way to
// hold the modifiers is not told when fewer do the same
#[test]
fn the_keys_of_a_command_are_found() {
    let keys = bound(&[
        "bind x \"impulse 10\"",
        "bind ctrl+y \"impulse 1; wait\"",
        "bind alt+ctrl+y \"impulse 1; wait\"",
        "bind z \"impulse 1\"",
        "in_bind 1 q \"impulse 1\"",
    ]);
    let found = |map, most| -> Vec<String> {
        let found = keys.keys_for(map, b"impulse 1", most);
        found.iter().map(|(key, slot)| key.name(*slot)).collect()
    };
    assert_eq!(found(0, 9), ["Ctrl+y", "z"]);
    assert_eq!(found(0, 1), ["Ctrl+y"]);
    assert_eq!(found(1, 9), ["q"]);
    assert!(found(2, 9).is_empty());
}

// spec CSM-23.6: `bind` without a command shows the one that there is
// spec CSM-23.6: a key, a map or a modifier that there is not is told only with `cl_warncmd`
#[test]
fn bind_says_what_a_key_does() {
    let mut keys = bound(&[
        "bind x \"say hi\"",
        "bindlevel y 3 go",
        "bind z echo  a \"b c\"",
    ]);
    let mut say = |line: &str| {
        let alias = |name: &[u8]| (name == b"go").then(|| b"impulse 1".to_vec());
        match keys.bind(line.as_bytes(), alias) {
            BindReply::Say(text) => text,
            BindReply::Warn(text) => format!("warning: {text}"),
            BindReply::Nothing => String::new(),
        }
    };
    assert_eq!(
        say("bind x"),
        "^[\"x\"\\type\\bind say hi x^] = \"say hi\"\n"
    );
    assert_eq!(
        say("bind y"),
        "^[\"y\"\\type\\bind y \"go\"^] = ^[\"go\"\\type\\alias go \"impulse 1\"^]\n"
    );
    assert_eq!(say("bind ctrl+q"), "\"Ctrl+q\" is not bound\n");
    assert_eq!(
        say("bind"),
        "bind <key> [command] : attach a command to a key\n"
    );
    assert_eq!(
        say("bindlevel x"),
        "bindlevel <key> <level> [command] : attach a command to a key\n"
    );
    assert_eq!(
        say("bind nokey a"),
        "warning: \"nokey\" isn't a valid key\n"
    );
    assert_eq!(say("in_bind 9 x a"), "warning: unsupported bindmap 9\n");
    assert_eq!(
        say("in_bind 1 ctrl+x a"),
        "warning: modifiers cannot be combined with bindmaps\n"
    );
    // Several words are kept as they were typed.
    assert_eq!(
        keys.command(key("z"), BindSlot::default()).unwrap(),
        b"echo  a \"b c\""
    );
    let usage = "unbind <key> : remove commands from a key\n".to_owned();
    assert_eq!(keys.unbind(b"unbind"), BindReply::Say(usage.clone()));
    assert_eq!(keys.unbind(b"unbind x y"), BindReply::Say(usage));
    let unknown = "\"nokey\" isn't a valid key\n".to_owned();
    assert_eq!(keys.unbind(b"unbind nokey"), BindReply::Warn(unknown));
}

// spec CSM-23.7: the lines that are written make the same commands again
#[test]
fn the_commands_are_written_for_a_config() {
    let lines = [
        "bind \"x\" jump",
        "bind ctrl+x kill",
        "bind \";\" \"say \\\"hi\\\"\"",
        "bind shift+F1 +speed",
        "bind + bigger",
        "in_bind 3 SPACE wave",
        "bind F2 \"\"",
    ];
    let keys = bound(&lines);
    let written = String::from_utf8(keys.write()).unwrap();
    assert!(written.contains("bind x \"jump\"\nbind \"Ctrl+x\" \"kill\"\n"));
    assert!(
        written.contains("in_bind 3 \"SPACE\" \"wave\"\n"),
        "{written}"
    );
    let lines: Vec<&str> = written.lines().collect();
    assert_eq!(bound(&lines), keys);
    let mut keys = keys;
    keys.unbind_all();
    assert!(keys.write().is_empty());
}

// spec CSM-23.8: a command that starts with + runs with the key's number, and with - once the key
// comes up
#[test]
fn a_key_runs_its_command() {
    let mut keys = bound(&["bind x +jump", "bind y kill", "bind shift+y wave"]);
    let (x, y) = (key("x"), key("y"));
    assert_eq!(runs(&mut keys, x), "+jump 120\n");
    assert!(keys.is_down(x));
    // The system repeats a key that is held.
    assert_eq!(keys.press(x), Press::Repeated);
    assert!(keys.run(x, Press::Repeated).is_empty());
    assert_eq!(releases(&mut keys, x), "-jump 120\n");
    assert_eq!(releases(&mut keys, x), "");
    assert!(!keys.is_down(x));
    assert_eq!(runs(&mut keys, y), "kill\n");
    assert_eq!(releases(&mut keys, y), "");
    keys.press(KeyNumber::RIGHT_SHIFT);
    assert_eq!(runs(&mut keys, y), "wave\n");
}

// spec CSM-23.8: what a key has not let go of is let go before it runs something else
#[test]
fn a_key_lets_go_of_what_it_ran_before() {
    let mut keys = bound(&["bind x +jump"]);
    let x = key("x");
    runs(&mut keys, x);
    // Something else had the keys as it came up.
    keys.let_go(x);
    assert_eq!(runs(&mut keys, x), "+jump 120\n");
    keys.let_go(x);
    keys.set(x, Slots::All, Some(b"+back"));
    assert_eq!(runs(&mut keys, x), "-jump 120\n+back 120\n");
}

// spec CSM-23.9: a right key without a command runs the left one's, and a gamepad has commands of
// its own
#[test]
fn a_key_without_a_command_may_still_do_something() {
    let mut keys = bound(&["bind SHIFT +speed", "bind LWIN menu"]);
    assert_eq!(runs(&mut keys, KeyNumber::RIGHT_SHIFT), "+speed 138\n");
    assert_eq!(releases(&mut keys, KeyNumber::RIGHT_SHIFT), "-speed 138\n");
    assert_eq!(runs(&mut keys, RIGHT_WINDOWS), "menu\n");
    assert_eq!(runs(&mut keys, GAMEPAD_A), "impulse 10\n");
    keys.let_go(GAMEPAD_A);
    keys.set(GAMEPAD_A, Slots::All, Some(b"+jump"));
    assert_eq!(runs(&mut keys, GAMEPAD_A), "+jump 233\n");
    assert_eq!(runs(&mut keys, F1), "");
}

// spec CSM-23.10: one shift going down lets the other go
#[test]
fn a_shift_that_was_forgotten_is_told() {
    let (left, right) = (KeyNumber::LEFT_SHIFT, KeyNumber::RIGHT_SHIFT);
    let mut keys = KeyBinds::default();
    assert_eq!(keys.forgotten_shift(left), None);
    keys.press(right);
    assert_eq!(keys.forgotten_shift(left), Some(right));
    assert_eq!(keys.forgotten_shift(right), None);
    assert_eq!(keys.forgotten_shift(F1), None);
    keys.press(left);
    assert_eq!(keys.forgotten_shift(left), None);
}
