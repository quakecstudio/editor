// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    reason = "test code: a failed index is a failed test"
)]

use super::NetAdr;

// spec QW-21.1: `NET_AdrToString` writes `"%i.%i.%i.%i:%i"`; local client n is at
// `127.0.0.1:27001 + n` with qport `1000 + n`, the server at `127.0.0.1:27500`
#[test]
fn addresses_print_as_id_writes_them() {
    assert_eq!(NetAdr::SERVER.to_string(), "127.0.0.1:27500");
    let (adr, qport) = NetAdr::local_client(2);
    assert_eq!(
        (adr.to_string(), qport),
        ("127.0.0.1:27003".to_owned(), 1002)
    );
    assert_eq!(NetAdr::new([10, 0, 0, 255], 0).to_string(), "10.0.0.255:0");
}

// spec QW-21.1: `NET_CompareBaseAdr` compares the IP alone
#[test]
fn the_base_address_is_the_ip() {
    let (a, _) = NetAdr::local_client(0);
    let (b, _) = NetAdr::local_client(1);
    assert!(a.same_base(b));
    assert!(a.same_base(NetAdr::SERVER));
    assert!(a.is_loopback());
    for i in 0..4 {
        let mut ip = [127, 0, 0, 1];
        ip[i] ^= 1;
        assert!(!NetAdr::new(ip, 27001).same_base(a), "byte {i}");
        assert!(!NetAdr::new(ip, 27001).is_loopback());
    }
    assert_eq!(a.with_port(5).port(), 5);
    assert!(a.with_port(5).same_base(a));
}

// spec QW-21.15: `NET_StringToAdr` reads the IP up to the first `:` and the port after the last,
// its low 16 bits, 0 with none; a dotted IP it cannot read is 255.255.255.255, and a host name
// is not looked up
#[test]
fn text_reads_as_net_string_to_adr_reads_it() {
    assert_eq!(NetAdr::from_text(b"127.0.0.1:27500"), Some(NetAdr::SERVER));
    assert_eq!(
        NetAdr::from_text(b"10.0.0.7"),
        Some(NetAdr::new([10, 0, 0, 7], 0))
    );
    assert_eq!(
        NetAdr::from_text(b"10.0.0.7:1:27001"),
        Some(NetAdr::new([10, 0, 0, 7], 27001))
    );
    assert_eq!(
        NetAdr::from_text(b"10.0.0.7:65537"),
        Some(NetAdr::new([10, 0, 0, 7], 1))
    );
    assert_eq!(
        NetAdr::from_text(b"10.0.0.7:"),
        Some(NetAdr::new([10, 0, 0, 7], 0))
    );
    for bad in [
        &b"1.2.3"[..],
        b"1.2.3.4.5",
        b"1.2.3.256",
        b"1..2.3",
        b"1.2.3.x",
    ] {
        assert_eq!(
            NetAdr::from_text(bad),
            Some(NetAdr::new([255; 4], 0)),
            "{bad:?}"
        );
    }
    assert_eq!(NetAdr::from_text(b"localhost:27500"), None);
    assert_eq!(NetAdr::from_text(b""), None);
}
