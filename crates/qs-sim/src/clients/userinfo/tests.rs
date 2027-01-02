// SPDX-License-Identifier: GPL-3.0-or-later

use super::{NameChanges, color_text, named_color, plain_name, unnumbered};

// spec FTEBI-34.12: the sixth change in five seconds is one too many
#[test]
fn a_client_may_not_change_its_name_all_the_time() {
    let mut names = NameChanges::default();
    for _ in 0..6 {
        assert!(!names.is_spam(100.0));
    }
    assert!(names.is_spam(105.0));
    assert!(!names.is_spam(105.1), "the count begins again");
}

// spec FTEBI-34.8: what a name has in common with others that look like it
#[test]
fn a_name_is_read_without_its_looks() {
    for (name, plain) in [
        (b"R4NG3R_1".as_slice(), b"rangerl".as_slice()),
        (b"a b~c0", b"abco"),
        // Quake's other letters, which are the same with the highest bit.
        (b"\xd2ed\xa0\xb3", b"rede"),
        (b"a\xffb\x9f", b"ab\x9f"),
        // The golden digits.
        (b"\x12\x13\x1a\x1b", b"018\x1b"),
    ] {
        assert_eq!(plain_name(name), plain, "{name:?}");
    }
}

// spec FTEBI-34.11: the number that a taken name has in front of it
#[test]
fn a_number_goes_from_a_name() {
    for (name, rest) in [
        (b"(1)a".as_slice(), b"a".as_slice()),
        (b"(123)a", b"a"),
        (b"(1234)a", b"(1234)a"),
        (b"()a", b"()a"),
        (b"(1a", b"(1a"),
        (b"1)a", b"1)a"),
    ] {
        assert_eq!(unnumbered(name), rest, "{name:?}");
    }
}

// spec FTEBI-34.13: a colour of red, green and blue, whose highest byte is always set
#[test]
fn a_color_may_be_any() {
    assert_eq!(named_color(b"0xff8000").cast_unsigned(), 0xffff_8000);
    assert_eq!(named_color(b"0x1ff8000").cast_unsigned(), 0xffff_8000);
    assert_eq!(named_color(b"15"), 13);
    let black = named_color(b"0x0");
    assert_eq!(color_text(black, black), b"0");
    assert_eq!(color_text(3, black), b"0x3");
    assert_eq!(color_text(3, 2), b"3");
}
