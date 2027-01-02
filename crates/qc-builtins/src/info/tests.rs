// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "test code: a missing value is a failed test"
)]

use qc_progs::{Engine, Game, GameProfile};

use super::{
    ClientSlot, HighChars, InfoChange, InfoRefusal, InfoString, InfoTable, InfoValue,
    MAX_INFO_STRING, QuakeWorldInfo, is_large,
};

/// A server that FTEQW runs.
fn fteqws() -> QuakeWorldInfo {
    QuakeWorldInfo::of(GameProfile::new(Game::Quake, Engine::Fteqw).unwrap())
}

fn info(text: &[u8]) -> InfoString {
    InfoString::of(text, MAX_INFO_STRING)
}

// spec QW-9.2: a key's value is the first pair's whose key matches exactly, read with or
// without the leading separator
#[test]
fn a_value_is_the_first_matching_pairs() {
    let user = info(b"\\name\\player\\topcolor\\4\\name\\other");
    assert_eq!(user.value_for_key(b"name"), b"player");
    assert_eq!(user.value_for_key(b"topcolor"), b"4");
    assert_eq!(user.value_for_key(b"Name"), b"");
    assert_eq!(user.value_for_key(b"top"), b"");
    assert_eq!(info(b"name\\player").value_for_key(b"name"), b"player");
}

// spec QW-9.2: the search ends with nothing when the text ends inside a key, so a last key
// with no value is never found, and an empty text holds nothing
#[test]
fn a_key_cut_short_has_no_value() {
    assert_eq!(info(b"\\name\\player\\msg").value_for_key(b"msg"), b"");
    assert_eq!(info(b"\\name\\").value_for_key(b"name"), b"");
    assert_eq!(info(b"\\name").value_for_key(b"name"), b"");
    assert_eq!(info(b"").value_for_key(b""), b"");
    assert_eq!(info(b"\\\\x").value_for_key(b""), b"x");
}

// spec QW-9.1: a client's info string ends at its first NUL
#[test]
fn the_text_ends_at_its_nul() {
    let user = info(b"\\name\\player\0\\msg\\1");
    assert_eq!(user.as_bytes(), b"\\name\\player");
}

// spec QW-9.3: removing a key takes out its first pair, separator and all, and nothing for a
// missing key or one holding a separator
#[test]
fn removing_a_key_takes_out_its_pair() {
    let mut user = info(b"\\name\\player\\msg\\1\\rate\\2500");
    user.remove_key(b"msg");
    assert_eq!(user.as_bytes(), b"\\name\\player\\rate\\2500");
    user.remove_key(b"name");
    assert_eq!(user.as_bytes(), b"\\rate\\2500");
    user.remove_key(b"rate");
    assert_eq!(user.as_bytes(), b"");
    let mut user = info(b"\\a\\1\\b\\2");
    user.remove_key(b"c");
    user.remove_key(b"a\\1");
    user.remove_key(b"");
    assert_eq!(user.as_bytes(), b"\\a\\1\\b\\2");
}

// spec QW-9.3: removing the keys with a prefix takes out every pair whose key starts with it,
// and stops at a text that ends inside a key
#[test]
fn removing_prefixed_keys_takes_out_each_pair() {
    let mut user = info(b"\\_pw\\x\\name\\player\\_a\\1\\msg\\_b");
    user.remove_prefixed_keys(b'_');
    assert_eq!(user.as_bytes(), b"\\name\\player\\msg\\_b");
    let mut user = info(b"\\name\\p\\_last");
    user.remove_prefixed_keys(b'_');
    assert_eq!(user.as_bytes(), b"\\name\\p\\_last");
    // A value starting with the prefix is not a key.
    let mut user = info(b"\\name\\_x\\k\\v");
    user.remove_prefixed_keys(b'_');
    assert_eq!(user.as_bytes(), b"\\name\\_x\\k\\v");
    let mut user = info(b"_a\\1");
    user.remove_prefixed_keys(b'_');
    assert_eq!(user.as_bytes(), b"");
    let mut user = info(b"");
    user.remove_prefixed_keys(b'_');
    assert_eq!(user.as_bytes(), b"");
}

// spec QW-9.3: a set key is removed and added again at the end, and an empty value only
// removes it
#[test]
fn setting_a_key_moves_it_to_the_end() {
    let mut user = info(b"\\name\\player\\msg\\1");
    assert_eq!(
        user.set_value_for_key(b"name", b"other", HighChars::Kept),
        Ok(())
    );
    assert_eq!(user.as_bytes(), b"\\msg\\1\\name\\other");
    assert_eq!(user.set_value_for_key(b"msg", b"", HighChars::Kept), Ok(()));
    assert_eq!(user.as_bytes(), b"\\name\\other");
}

// spec QW-9.3: separators, quotes and keys or values past 63 bytes are refused, and only the
// star setter sets a star key
#[test]
fn bad_keys_and_values_are_refused() {
    let mut user = info(b"\\name\\player");
    let long = [b'a'; 64];
    let cases: [(&[u8], &[u8], InfoRefusal); 6] = [
        (b"a\\b", b"1", InfoRefusal::Backslash),
        (b"a", b"1\\2", InfoRefusal::Backslash),
        (b"a\"", b"1", InfoRefusal::Quote),
        (b"a", b"\"", InfoRefusal::Quote),
        (&long, b"1", InfoRefusal::TooLong),
        (b"a", &long, InfoRefusal::TooLong),
    ];
    for (key, value, refusal) in cases {
        assert_eq!(
            user.set_value_for_key(key, value, HighChars::Kept),
            Err(refusal)
        );
    }
    assert_eq!(
        user.set_value_for_key(b"*spectator", b"1", HighChars::Kept),
        Err(InfoRefusal::StarKey)
    );
    assert_eq!(
        user.set_value_for_star_key(b"*spectator", b"1", HighChars::Kept),
        Ok(())
    );
    let sixty_three = [b'a'; 63];
    assert_eq!(
        user.set_value_for_key(&sixty_three, b"1", HighChars::Kept),
        Ok(())
    );
    assert_eq!(
        user.set_value_for_key(b"k", &sixty_three, HighChars::Kept),
        Ok(())
    );
    assert_eq!(user.value_for_key(b"k"), sixty_three);
    assert_eq!(InfoRefusal::StarKey.message(), "Can't set * keys\n");
}

// spec QW-9.3: a new pair that would take the text past its size is refused, and so is a new
// value for a key whose replacement would, though only after the old pair is removed; a text
// of exactly its size is kept
#[test]
fn the_text_keeps_to_its_size() {
    let mut small = InfoString::of(b"\\a\\1", 10);
    assert_eq!(
        small.set_value_for_key(b"b", b"12", HighChars::Kept),
        Ok(())
    );
    assert_eq!(small.as_bytes(), b"\\a\\1\\b\\12");
    assert_eq!(
        small.set_value_for_key(b"c", b"1", HighChars::Kept),
        Err(InfoRefusal::Exceeded)
    );
    assert_eq!(
        small.set_value_for_key(b"b", b"1234", HighChars::Kept),
        Err(InfoRefusal::Exceeded)
    );
    assert_eq!(small.as_bytes(), b"\\a\\1\\b\\12");
    // The second check comes after the old pair is removed: a key whose old value is empty
    // passes the first and loses its pair when the new one does not fit.
    let mut emptied = InfoString::of(b"\\b\\\\a\\1", 8);
    assert_eq!(
        emptied.set_value_for_key(b"b", b"12", HighChars::Kept),
        Err(InfoRefusal::Exceeded)
    );
    assert_eq!(emptied.as_bytes(), b"\\a\\1");
    // A replacement that takes the text to exactly its size is kept.
    let mut exact = InfoString::of(b"\\a\\1\\b\\12", 10);
    assert_eq!(
        exact.set_value_for_key(b"b", b"123", HighChars::Kept),
        Ok(())
    );
    assert_eq!(exact.as_bytes(), b"\\a\\1\\b\\123");
    let mut full = InfoString::of(b"\\a\\1", 9);
    assert_eq!(full.set_value_for_key(b"b", b"12", HighChars::Kept), Ok(()));
    assert_eq!(full.as_bytes(), b"\\a\\1\\b\\12");
}

// spec QW-9.3: a new pair keeps no byte up to 13, and with high characters filtered each byte
// is masked to seven bits and kept only from 32
#[test]
fn a_new_pair_drops_control_bytes() {
    let mut user = info(b"");
    assert_eq!(
        user.set_value_for_key(b"n", b"a\x0db\x0ec\xe1\x81", HighChars::Kept),
        Ok(())
    );
    assert_eq!(user.value_for_key(b"n"), b"ab\x0ec\xe1\x81");
    let mut user = info(b"");
    assert_eq!(
        user.set_value_for_key(b"n", b"a\x0eb\xe1\x81", HighChars::Filtered),
        Ok(())
    );
    assert_eq!(user.value_for_key(b"n"), b"aba");
    let mut user = info(b"");
    assert_eq!(
        user.set_value_for_key(b"n", b"a b\x1f", HighChars::Filtered),
        Ok(())
    );
    assert_eq!(user.value_for_key(b"n"), b"a b");
}

// spec QW-14.4: the client's build keeps every byte of a name, masks and filters any other
// key's as the server's filtered setting does, and lowers a team's, key and all
#[test]
fn the_clients_build_keeps_only_a_names_high_bytes() {
    let mut user = info(b"");
    assert_eq!(
        user.set_value_for_key(b"name", b"\xd2a\x0eb", HighChars::Client),
        Ok(())
    );
    assert_eq!(user.value_for_key(b"name"), b"\xd2a\x0eb");
    assert_eq!(
        user.set_value_for_key(b"skin", b"\xc2Lu\x1fe", HighChars::Client),
        Ok(())
    );
    assert_eq!(user.value_for_key(b"skin"), b"BLue");
    assert_eq!(
        user.set_value_for_key(b"TEAM", b"\xc2LUE", HighChars::Client),
        Ok(())
    );
    assert_eq!(user.value_for_key(b"team"), b"blue");
}

// spec QW-9.5: a duplicate name's cut is written into the buffer its lookup took
#[test]
fn a_buffer_can_be_cut() {
    let mut info = QuakeWorldInfo::default();
    info.replace(
        InfoTable::Local,
        InfoString::of(b"\\name\\player", MAX_INFO_STRING),
    );
    let found = info.value_for_key(InfoTable::Local, b"name");
    let InfoValue::Found { buffer, .. } = found else {
        unreachable!("name is set: {found:?}");
    };
    assert_eq!(info.buffer(buffer), b"player");
    info.truncate_buffer(buffer, 3);
    assert_eq!(info.buffer(buffer), b"pla");
}

// spec FTEBI-34.2: a value may be any bytes of any length, and none takes the key away
// spec FTEBI-34.10: each change of a value is kept until the clients are told
#[test]
fn a_key_has_any_bytes() {
    let table = InfoTable::User(ClientSlot::new(3));
    let mut info = fteqws();
    let key = |info: &QuakeWorldInfo| info.blob_for_key(table, b"hat");
    assert_eq!(key(&info), None);
    for value in [
        b"red".to_vec(),
        b"a\\b\n\0".to_vec(),
        vec![b'x'; 5000],
        b"blue".to_vec(),
    ] {
        assert_eq!(
            info.set_blob_for_key(table, b"hat", &value),
            InfoChange::Changed
        );
        assert_eq!(key(&info), Some(value.clone()));
        assert_eq!(info.take_changes(), [(table, b"hat".to_vec())].into());
        assert_eq!(
            info.set_blob_for_key(table, b"hat", &value),
            InfoChange::Same
        );
        assert!(info.take_changes().is_empty());
    }
    assert_eq!(
        info.set_blob_for_key(table, b"hat", b""),
        InfoChange::Changed
    );
    assert_eq!(key(&info), None);
    assert_eq!(info.blob_for_key(InfoTable::Server, b"hat"), None);
}

// spec FTEBI-34.2: a list of one string's keys has its own values of any bytes, and no other's
#[test]
fn the_keys_of_one_string_are_listed() {
    let user = InfoTable::User(ClientSlot::new(3));
    let mut info = fteqws();
    for (table, key, value) in [
        (user, b"hat", &b"a\0b"[..]),
        (user, b"top", b"4"),
        (InfoTable::Server, b"map", b"c\0d"),
        (InfoTable::Server, b"fps", b"72"),
    ] {
        let _changed = info.set_blob_for_key(table, key, value);
    }
    let pair = |key: &[u8], value: &[u8]| (key.to_vec(), value.to_vec());
    assert_eq!(
        info.pairs(user),
        [pair(b"top", b"4"), pair(b"hat", b"a\0b")]
    );
    assert_eq!(
        info.pairs(InfoTable::Server),
        [pair(b"fps", b"72"), pair(b"map", b"c\0d")]
    );
    assert!(info.pairs(InfoTable::Local).is_empty());
}

// spec FTEBI-34.2: a value that id's string cannot hold goes as the others do
#[test]
fn another_value_takes_the_place_of_any_bytes() {
    let table = InfoTable::Server;
    let blob = || {
        let mut info = fteqws();
        let _changed = info.set_blob_for_key(table, b"hat", b"a\0b");
        drop(info.take_changes());
        info
    };
    let mut info = blob();
    info.set_value_for_key(table, b"hat", b"red", HighChars::Kept)
        .unwrap();
    assert_eq!(info.blob_for_key(table, b"hat"), Some(b"red".to_vec()));
    assert_eq!(info.take_changes().len(), 1);
    let mut info = blob();
    info.remove_key(table, b"hat");
    assert_eq!(info.blob_for_key(table, b"hat"), None);
    assert_eq!(info.take_changes().len(), 1);
    info.remove_key(table, b"hat");
    assert!(info.take_changes().is_empty());
    let slot = ClientSlot::new(1);
    let _changed = info.set_blob_for_key(InfoTable::User(slot), b"hat", b"a\0b");
    info.clear_user(slot);
    assert_eq!(info.blob_for_key(InfoTable::User(slot), b"hat"), None);
}

// spec FTEBI-34.2: a text ends at its first 0, and after 1023 bytes
#[test]
fn a_value_is_read_as_a_text() {
    let table = InfoTable::Server;
    let mut info = fteqws();
    let mut text = |value: &[u8]| {
        let _change = info.set_blob_for_key(table, b"hat", value);
        info.text_for_key(table, b"hat")
    };
    assert_eq!(text(b"red"), b"red");
    assert_eq!(text(b"a\0b"), b"a");
    assert_eq!(
        text(b"a\rb"),
        b"a\rb",
        "the last byte that an info string drops"
    );
    assert_eq!(text(&[b'x'; 2000]), [b'x'; 1023]);
    assert_eq!(text(&[b'x'; 1023]), [b'x'; 1023]);
    assert_eq!(text(b""), b"");
}

// spec FTEBI-34.2: every way to set a key takes any value, and none refuses one
#[test]
fn a_command_sets_any_value_under_fteqw() {
    let table = InfoTable::User(ClientSlot::new(0));
    let mut info = fteqws();
    for value in [
        &[b'x'; 700][..],
        b"a\\b",
        b"\"q\"",
        b"\x85high",
        b"a\nb",
        b"",
    ] {
        let set = info.set_value_for_star_key(table, b"hat", value, HighChars::Kept);
        assert_eq!(set, Ok(()));
        assert_eq!(info.text_for_key(table, b"hat"), value);
        assert_eq!(info.value_for_key(table, b"hat").text(), value);
    }
    // More keys than the string of id's server has room for.
    for n in 0..100 {
        let key = format!("key{n}");
        let set = info.set_value_for_star_key(table, key.as_bytes(), &[b'y'; 40], HighChars::Kept);
        assert_eq!(set, Ok(()));
    }
    assert_eq!(info.text_for_key(table, b"key0"), [b'y'; 40]);
    assert_eq!(info.text_for_key(table, b"key99"), [b'y'; 40]);
    info.remove_key(table, b"key0");
    assert_eq!(info.text_for_key(table, b"key0"), b"");
    let changes = info.take_changes();
    assert!(changes.contains(&(table, b"key0".to_vec())));
    // Id's server refuses what its string cannot hold.
    let mut ids = QuakeWorldInfo::default();
    let set = ids.set_value_for_star_key(table, b"hat", &[b'x'; 700], HighChars::Kept);
    assert!(set.is_err());
}

// spec FTEBI-34.10: what QuakeWorld's own messages cannot carry
#[test]
fn some_values_are_large() {
    for part in [
        &[b'x'; 64][..],
        b"a\0",
        b"a\xff",
        b"a\\b",
        b"a\"",
        b"a\nb",
        b"a\rb",
        b"a$b",
        b"a;b",
    ] {
        assert!(is_large(part), "{part:?}");
    }
    for part in [&[b'x'; 63][..], b"", b"a b\x85"] {
        assert!(!is_large(part), "{part:?}");
    }
    let table = InfoTable::Server;
    let mut info = fteqws();
    // The string that the clients are sent leaves them out.
    let _change = info.set_blob_for_key(table, b"small", &[b'x'; 63]);
    let _change = info.set_blob_for_key(table, b"large", &[b'x'; 64]);
    let _change = info.set_blob_for_key(table, &[b'k'; 64], b"1");
    assert_eq!(
        info.table(table).as_bytes(),
        [b"\\small\\".as_slice(), &[b'x'; 63]].concat()
    );
}
