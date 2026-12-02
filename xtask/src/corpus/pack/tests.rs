// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline tests of fetching a pack: a small archive served by [`FakeNet`].

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::super::archive::tests::zip;
use super::super::fetch::cmd_fetch;
use super::super::fetch::tests::{FakeNet, TempDir};
use super::super::manifest::{Entry, Manifest};
use super::fetch_pack;
use crate::oracles::sha256::hex_digest;

const URL: &str = "https://example.org/jam.zip";
const README: &[u8] = b"You MAY distribute this file.";

fn archive() -> Vec<u8> {
    zip(
        &[("jam/readme.txt", README), ("jam/maps/a.bsp", b"bsp")],
        true,
    )
}

fn manifest(body: &[u8]) -> Manifest {
    Manifest {
        pack: vec![
            Entry {
                id: "jam".to_owned(),
                url: URL.to_owned(),
                sha256: hex_digest(body),
                use_: "fetch-at-test".to_owned(),
                evidence: vec!["jam/readme.txt".to_owned()],
                members: [("jam/readme.txt".to_owned(), hex_digest(README))].into(),
                ..Entry::default()
            },
            Entry {
                id: "closed".to_owned(),
                use_: "never".to_owned(),
                reason: "its readme forbids it".to_owned(),
                ..Entry::default()
            },
        ],
        ..Manifest::default()
    }
}

// L-96: a pack is downloaded by SHA-256 and kept whole, and a second fetch is offline.
#[test]
fn a_pack_is_fetched_once_and_kept_whole() {
    let dest = TempDir::new();
    let body = archive();
    let m = manifest(&body);
    let net = FakeNet::serving(URL, &body);
    let path = fetch_pack(&m, "jam", &dest.0, &net).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), body);
    assert_eq!(net.calls(), 1);
    assert_eq!(fetch_pack(&m, "jam", &dest.0, &net).unwrap(), path);
    assert_eq!(net.calls(), 1);
}

// L-96: its license file is checked in the archive; a changed or missing one fails.
#[test]
fn a_pack_license_member_is_checked() {
    let body = archive();
    let mut m = manifest(&body);
    m.pack[0]
        .members
        .insert("jam/readme.txt".to_owned(), "0".repeat(64));
    let net = FakeNet::serving(URL, &body);
    let err = fetch_pack(&m, "jam", &TempDir::new().0, &net).unwrap_err();
    assert!(err.contains("pack jam: jam/readme.txt: sha256"), "{err}");
    let mut m = manifest(&body);
    m.pack[0]
        .members
        .insert("jam/LICENSE".to_owned(), "0".repeat(64));
    let err = fetch_pack(&m, "jam", &TempDir::new().0, &net).unwrap_err();
    assert_eq!(err, "pack jam: no member jam/LICENSE");
}

// L-96: an archive whose SHA-256 differs from the manifest's is not kept.
#[test]
fn a_changed_pack_archive_fails() {
    let m = manifest(b"another release");
    let net = FakeNet::serving(URL, &archive());
    let err = fetch_pack(&m, "jam", &TempDir::new().0, &net).unwrap_err();
    assert!(
        err.starts_with("pack jam: https://example.org/jam.zip: sha256"),
        "{err}"
    );
}

// L-96: a pack its terms keep out is refused with the reason, and an unknown one is an error.
#[test]
fn a_never_or_unknown_pack_is_refused() {
    let m = manifest(&archive());
    let net = FakeNet::default();
    let err = fetch_pack(&m, "closed", &TempDir::new().0, &net).unwrap_err();
    assert_eq!(
        err,
        "pack closed: use = never, so it is never fetched (its readme forbids it)"
    );
    let err = fetch_pack(&m, "nosuch", &TempDir::new().0, &net).unwrap_err();
    assert_eq!(err, "pack nosuch: no such pack in the manifest");
    assert_eq!(net.calls(), 0);
}

// L-96: a fetch of the whole corpus leaves packs out; one is fetched only by name.
#[test]
fn packs_are_fetched_only_by_name() {
    let dest = TempDir::new();
    let body = archive();
    let m = manifest(&body);
    let net = FakeNet::serving(URL, &body);
    assert!(cmd_fetch(&m, &dest.0, &[], &net).is_empty());
    assert_eq!(net.calls(), 0);
    assert!(cmd_fetch(&m, &dest.0, &["jam".to_owned()], &net).is_empty());
    assert_eq!(net.calls(), 1);
}
