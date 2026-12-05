// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap, index or match is a failed test"
)]

use std::rc::Rc;

use qc_progs::{Game, Progs, ReadOptions};

use super::super::tests::{
    TIC, checked_models, console_lines, quake_world_progs, settled, settled_with,
};
use super::super::{Files, MemoryFiles};
use super::{FREE, IpFilter, IpFilters, MAX_IPFILTERS};
use crate::World;
use crate::clients::connection::NetAdr;
use crate::world::LoadOptions;

const OUTSIDE: NetAdr = NetAdr::new([10, 0, 0, 7], 27001);

/// The packets the server sent back to `to` after `text` came from it out of band.
fn ask(world: &mut World, progs: &Progs<'_>, to: NetAdr, text: &str) -> Vec<Vec<u8>> {
    let mut packet = vec![0xff; 4];
    packet.extend_from_slice(text.as_bytes());
    world.send_connectionless(to, packet);
    world.frame(progs, TIC).unwrap();
    world
        .take_connectionless(to)
        .into_iter()
        .map(|(_, packet)| packet)
        .collect()
}

// spec QW-23.3: `StringToFilter` reads up to four numbers, each cut to a byte, masking each
// one not 0 and passing over any one byte after it; text not starting with a digit where a
// number is wanted is bad
#[test]
fn a_filter_reads_up_to_four_numbers() {
    let filter = IpFilter::from_text(b"192.168.0").ok().unwrap();
    assert_eq!(filter.compare, [192, 168, 0, 0]);
    assert_eq!(filter.mask, [255, 255, 0, 0]);
    let filter = IpFilter::from_text(b"10x300-1.2.3.4").ok().unwrap();
    assert_eq!(
        filter.compare,
        [10, 44, 1, 2],
        "300 cut to a byte; any separator"
    );
    assert_eq!(filter.mask, [255, 255, 255, 255]);
    let Err(bad) = IpFilter::from_text(b"10..1") else {
        panic!("a missing number is bad");
    };
    assert_eq!(bad.message(), b"Bad filter address: .1\n");
    let Err(bad) = IpFilter::from_text(b"") else {
        panic!("nothing is bad");
    };
    assert_eq!(bad.message(), b"Bad filter address: \n");
    // A trailing separator ends the text: the next number is wanted and missing.
    assert!(IpFilter::from_text(b"10.").is_err());
}

// spec QW-23.3: `addip` takes the first free entry or a new one, `listip` prints each compare
// `%3i` apart, and `removeip` removes the entry with the same mask and compare
#[test]
fn addip_listip_and_removeip() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert!(console_lines(&mut world, &progs, "addip 10.0.0.7").is_empty());
    assert!(console_lines(&mut world, &progs, "addip 192.168").is_empty());
    assert_eq!(
        console_lines(&mut world, &progs, "listip"),
        ["Filter list:", " 10.  0.  0.  7", "192.168.  0.  0"]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "removeip 10.0.0.8"),
        ["Didn't find 10.0.0.8."]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "removeip 10.0.0.7"),
        ["Removed."]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "removeip x"),
        ["Bad filter address: x"]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "listip"),
        ["Filter list:", "192.168.  0.  0"]
    );
}

// spec QW-23.3: a bad `addip` still takes its entry, freed with the compare `0xffffffff`,
// which the next `addip` takes again; 1024 entries are the most
#[test]
fn a_bad_addip_leaves_a_free_entry() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert_eq!(
        console_lines(&mut world, &progs, "addip"),
        ["Bad filter address: "]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "listip"),
        ["Filter list:", "255.255.255.255"]
    );
    assert!(console_lines(&mut world, &progs, "addip 1.2.3.4").is_empty());
    assert_eq!(
        console_lines(&mut world, &progs, "listip"),
        ["Filter list:", "  1.  2.  3.  4"]
    );
    world.builtins.quakeworld.filters = IpFilters(vec![
        IpFilter {
            mask: [255; 4],
            compare: [1; 4]
        };
        MAX_IPFILTERS
    ]);
    assert_eq!(
        console_lines(&mut world, &progs, "addip 5.6.7.8"),
        ["IP filter list is full"]
    );
    world.builtins.quakeworld.filters.0[3].compare = FREE;
    assert!(console_lines(&mut world, &progs, "addip 5.6.7.8").is_empty());
    assert_eq!(world.builtins.quakeworld.filters.0[3].compare, [5, 6, 7, 8]);
}

// spec QW-23.3: with `filterban` 1 a packet from an address listed is answered
// `"\nbanned.\n"` and read no further; with 0 only the addresses listed are read
#[test]
fn filterban_bans_or_admits_the_listed() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert_eq!(ask(&mut world, &progs, OUTSIDE, "ping"), [b"l".to_vec()]);
    drop(console_lines(&mut world, &progs, "addip 10.0.0"));
    let banned = b"\xff\xff\xff\xffn\nbanned.\n".to_vec();
    assert_eq!(
        ask(&mut world, &progs, OUTSIDE, "ping"),
        core::slice::from_ref(&banned)
    );
    // A 0 is not masked: `addip 10.0.0` bans all of 10.
    let other = NetAdr::new([11, 0, 0, 7], 27001);
    assert_eq!(
        ask(&mut world, &progs, NetAdr::new([10, 9, 9, 9], 1), "ping"),
        core::slice::from_ref(&banned)
    );
    assert_eq!(ask(&mut world, &progs, other, "ping"), [b"l".to_vec()]);
    drop(console_lines(&mut world, &progs, "filterban 0"));
    assert_eq!(ask(&mut world, &progs, OUTSIDE, "ping"), [b"l".to_vec()]);
    assert_eq!(ask(&mut world, &progs, other, "ping"), [banned]);
}

// spec QW-23.3: the filter checks a connected client's packets too: a banned client is read
// no more
#[test]
fn a_banned_clients_packets_are_not_read() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    super::super::tests::sign_on(
        &mut world,
        &progs,
        super::super::tests::first(),
        "\\name\\a",
    );
    let incoming = |world: &World| {
        super::super::tests::link(world, super::super::tests::first())
            .netchan
            .incoming()
    };
    let before = incoming(&world);
    world.frame(&progs, TIC).unwrap();
    assert!(incoming(&world) > before);
    drop(console_lines(&mut world, &progs, "addip 127.0.0.1"));
    let before = incoming(&world);
    world.frame(&progs, TIC).unwrap();
    assert_eq!(incoming(&world), before);
}

// spec QW-23.3: `writeip` writes `listip.cfg` under `com_gamedir`, an `addip` line of each
// entry's compare
#[test]
fn writeip_writes_an_addip_line_for_each() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files = Rc::new(MemoryFiles::default());
    let options = LoadOptions {
        files: Files::new(files.clone()),
        basedir: "/q".to_owned(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 2, checked_models(), options);
    drop(console_lines(&mut world, &progs, "addip 10.0.0.7"));
    drop(console_lines(&mut world, &progs, "addip 192.168"));
    assert_eq!(
        console_lines(&mut world, &progs, "writeip"),
        ["Writing /q/qw/listip.cfg."]
    );
    assert_eq!(
        files.file("/q/qw/listip.cfg").unwrap(),
        b"addip 10.0.0.7\naddip 192.168.0.0\n"
    );
}

// spec QW-23.3: `filterban` is returned as a `qboolean`, truncated for an address listed: with
// 0.5 neither a listed address nor any other is refused
#[test]
fn a_fractional_filterban_refuses_nothing() {
    let filters = IpFilters(vec![IpFilter::from_text(b"10").ok().unwrap()]);
    let listed = NetAdr::new([10, 1, 2, 3], 1);
    let other = NetAdr::new([11, 1, 2, 3], 1);
    assert!(!filters.refuses(listed, 0.5));
    assert!(!filters.refuses(other, 0.5));
    assert!(filters.refuses(listed, 1.0));
    assert!(filters.refuses(other, 0.0));
    assert!(!filters.refuses(other, -1.0));
    assert!(filters.refuses(listed, -1.0));
}
