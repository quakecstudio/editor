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
