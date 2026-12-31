// SPDX-License-Identifier: GPL-3.0-or-later

use super::Member;

/// What a member of these tests differs in.
#[derive(Default)]
struct Spec {
    name: &'static [u8],
    flags: u16,
    method: u16,
    extra: Vec<u8>,
    made_by: u16,
    attributes: u32,
}

impl Spec {
    fn member(self) -> Member {
        Member {
            name: String::new(),
            stored_name: self.name.to_vec(),
            extra: self.extra,
            made_by: self.made_by,
            attributes: self.attributes,
            method: self.method,
            flags: self.flags,
            compressed: 0,
            size: 0,
            offset: 0,
            crc: 0,
        }
    }
}

/// A part of an extra field.
fn part(tag: u16, bytes: &[u8]) -> Vec<u8> {
    let length = u16::try_from(bytes.len()).unwrap_or_default();
    [&tag.to_le_bytes(), &length.to_le_bytes(), bytes].concat()
}

fn name(spec: Spec) -> String {
    String::from_utf8_lossy(&spec.member().fteqw_name()).into_owned()
}

// spec FS-8.5: a zip's names are in small letters with `/`, in IBM's characters or in UTF-8.
#[test]
fn names_are_read_in_their_own_characters() {
    let plain = |name| {
        self::name(Spec {
            name,
            ..Spec::default()
        })
    };
    assert_eq!(plain(b"Maps\\START.bsp"), "maps/start.bsp");
    assert_eq!(plain(b"caf\x82\xe1\xff"), "caf\u{e9}\u{df}\u{a0}");
    let utf8 = Spec {
        name: "Café".as_bytes(),
        flags: 1 << 11,
        ..Spec::default()
    };
    assert_eq!(name(utf8), "café");
    let with = |version: u8| {
        let mut unicode = vec![version, 0, 0, 0, 0];
        unicode.extend_from_slice("Été.TXT".as_bytes());
        let extra = [part(0x7875, &[1, 2, 3]), part(0x7075, &unicode)].concat();
        name(Spec {
            name: b"other",
            extra,
            ..Spec::default()
        })
    };
    assert_eq!((with(1).as_str(), with(2).as_str()), ("Été.txt", "other"));
}

// spec FS-8.5: a member that is encrypted, a patch or packed another way is left out.
#[test]
fn members_ftes_reader_does_not_know() {
    let known = |flags, method| {
        let spec = Spec {
            flags,
            method,
            ..Spec::default()
        };
        spec.member().is_known()
    };
    assert!(known(0, 0) && known(1 << 11, 8));
    for flag in [0, 5, 6, 13] {
        assert!(!known(1 << flag, 8), "flag {flag}");
    }
    assert!(!known(0, 1) && !known(0, 14));
}

// spec FS-9.4: a link is told by the Unix mode of an archive made on a system that has them.
#[test]
fn links_are_told_by_their_mode() {
    let link = |system: u16, mode: u32| {
        let spec = Spec {
            made_by: system << 8 | 20,
            attributes: mode << 16,
            ..Spec::default()
        };
        spec.member().is_link()
    };
    assert!(link(3, 0xA1FF) && link(2, 0xA000) && link(16, 0xA000));
    assert!(!link(0, 0xA1FF) && !link(3, 0x81A4) && !link(3, 0x41ED));
}
