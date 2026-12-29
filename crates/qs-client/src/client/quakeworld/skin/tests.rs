// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or match is a failed test"
)]

use std::rc::Rc;

use qs_sim::protocol::quakeworld::{SVC_DOWNLOAD, SVC_STUFFTEXT, SVC_UPDATEUSERINFO};
use qs_sim::{Files, MemoryFiles};

use super::super::download::tests::{Disk, printed, read_with};
use super::super::tests::{Msg, commands, qw, signed_on};
use super::{Cached, MAX_CACHED_SKINS, SKIN_HEIGHT, SKIN_NAME, SKIN_WIDTH, SkinFault, SkinPic};
use crate::client::{Client, Event, ModelIndex};
use crate::scene::{SkinSource, Wearing};

/// The PCX header `Skin_Cache` reads, of a picture `xmax` and `ymax` across.
fn header(xmax: u16, ymax: u16) -> Vec<u8> {
    let mut raw = vec![0; 128];
    raw[..4].copy_from_slice(&[0x0a, 5, 1, 8]);
    raw[8..10].copy_from_slice(&xmax.to_le_bytes());
    raw[10..12].copy_from_slice(&ymax.to_le_bytes());
    raw
}

/// A PCX of two by two: the top row 5 and 6, the bottom a run of two 7s.
fn small_pcx() -> Vec<u8> {
    let mut raw = header(1, 2);
    raw.extend([5, 6, 0xC2, 7]);
    raw
}

/// `svc_updateuserinfo` for `slot` with `info`.
fn userinfo(slot: u8, info: &str) -> Msg {
    Msg::default()
        .byte(SVC_UPDATEUSERINFO)
        .byte(slot)
        .long(i32::from(slot))
        .string(info)
}

/// A signed-on client reading `disk`, with player `slot` named and wearing `info`.
fn wearing(disk: &mut Disk, slot: u8, info: &str) -> (Client, Vec<Event>) {
    let mut client = signed_on();
    let events = read_with(&mut client, disk, userinfo(slot, info)).unwrap();
    (client, events)
}

/// The name of the skin player `i` wears in the cache.
fn skin_name(client: &Client, i: usize) -> Vec<u8> {
    let qw = qw(client);
    qw.skins.cache[qw.players[i].skin.unwrap()].name.clone()
}

// spec QW-25.3: a PCX of version 5, RLE, 8 bits and within 320 by 200 is read row by row
// below `ymax` and to `xmax`, a byte with the top two bits set a run of its low six
#[test]
fn a_pcx_is_read_row_by_row_with_runs() {
    let pic = SkinPic::decode(&small_pcx()).unwrap();
    let texels = pic.texels();
    assert_eq!(texels.len(), SKIN_WIDTH * SKIN_HEIGHT);
    assert_eq!(&texels[..3], &[5, 6, 0]);
    assert_eq!(&texels[SKIN_WIDTH..SKIN_WIDTH + 3], &[7, 7, 0]);
    assert_eq!(texels[2 * SKIN_WIDTH], 0, "the row at ymax is not read");
}

// spec QW-25.3: a run may end up to two past `xmax`, so spill one texel on; one more is
// malformed
#[test]
fn a_run_may_spill_two_past_the_row() {
    let mut raw = header(0, 1);
    raw.extend([0xC2, 9]);
    let pic = SkinPic::decode(&raw).unwrap();
    assert_eq!(&pic.texels()[..3], &[9, 9, 0]);
    let mut raw = header(0, 1);
    raw.extend([0xC3, 9]);
    assert_eq!(SkinPic::decode(&raw), Err(SkinFault::Malformed));
}

// spec QW-25.3: the byte at the file's end reads as `COM_LoadTempFile`'s NUL, a read past it is
// malformed, and so is a file whose last read went past it
#[test]
fn a_short_pcx_is_malformed() {
    let mut raw = header(0, 2);
    raw.push(3);
    assert_eq!(SkinPic::decode(&raw), Err(SkinFault::Malformed));
    let mut raw = header(0, 2);
    raw.push(0xC1);
    assert_eq!(SkinPic::decode(&raw), Err(SkinFault::Malformed));
    let mut raw = header(0, 1);
    raw.push(4);
    assert_eq!(SkinPic::decode(&raw).unwrap().texels()[0], 4);
}

// spec QW-25.3: any other header, or a picture 320 or 200 across, is a bad skin
#[test]
fn a_header_that_is_not_a_skin_is_bad() {
    for (at, value) in [(0, 0x0b), (1, 4), (2, 0), (3, 4)] {
        let mut raw = small_pcx();
        raw[at] = value;
        assert_eq!(SkinPic::decode(&raw), Err(SkinFault::Bad), "byte {at}");
    }
    for (xmax, ymax) in [(320, 1), (1, 200)] {
        let mut raw = header(xmax, ymax);
        raw.extend([0; 4]);
        assert_eq!(SkinPic::decode(&raw), Err(SkinFault::Bad));
    }
    let mut raw = header(319, 0);
    raw.push(0);
    assert!(SkinPic::decode(&raw).is_ok(), "the edges are in");
    assert_eq!(SkinPic::decode(&[]), Err(SkinFault::Bad));
}

// spec QW-25.1: a cached skin's name is at most 15 characters
// spec QW-25.2: the userinfo's `skin` to its first `.`, else `baseskin`; `base` for a name
// with `..` or a leading `.`; a long name cached to 15 characters, and found again whole
#[test]
fn a_player_finds_their_skin_or_the_base() {
    let mut disk = Disk::default();
    let (mut client, _) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\tf_scout.pcx");
    assert_eq!(skin_name(&client, 2), b"tf_scout");
    client.set_base_skin(b"blue");
    read_with(&mut client, &mut disk, userinfo(3, "\\name\\Two")).unwrap();
    assert_eq!(skin_name(&client, 3), b"blue");
    for (slot, skin) in [(4, "../evil"), (5, ".hidden")] {
        let info = format!("\\name\\N\\skin\\{skin}");
        read_with(&mut client, &mut disk, userinfo(slot, &info)).unwrap();
        assert_eq!(skin_name(&client, usize::from(slot)), b"base");
    }
    let long = "averyveryverylongskin";
    let info = format!("\\name\\N\\skin\\{long}");
    read_with(&mut client, &mut disk, userinfo(6, &info)).unwrap();
    assert_eq!(skin_name(&client, 6), &long.as_bytes()[..SKIN_NAME]);
    let cached = qw(&client).skins.cache.len();
    read_with(&mut client, &mut disk, userinfo(7, &info)).unwrap();
    assert_eq!(
        qw(&client).skins.cache.len(),
        cached + 1,
        "15 characters are not the name"
    );
    read_with(
        &mut client,
        &mut disk,
        userinfo(8, "\\name\\N\\skin\\tf_scout"),
    )
    .unwrap();
    assert_eq!(qw(&client).players[8].skin, qw(&client).players[2].skin);
}

// spec QW-25.1: the cache holds 128 skins
// spec QW-25.2: a full cache is emptied and every skin found again
#[test]
fn a_full_cache_starts_again() {
    let mut disk = Disk::default();
    let (mut client, _) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\red");
    let state = client.qw_mut().unwrap();
    while state.skins.cache.len() < MAX_CACHED_SKINS {
        state.skins.cache.push(super::Skin {
            name: b"filler".to_vec(),
            cached: Cached::Unread,
        });
    }
    let events = read_with(&mut client, &mut disk, userinfo(3, "\\name\\N\\skin\\new")).unwrap();
    assert!(printed(&events).contains(&"Checking skins...\n".to_owned()));
    let names: Vec<_> = qw(&client)
        .skins
        .cache
        .iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(names, [b"red".to_vec(), b"new".to_vec()]);
}

// spec QW-25.3: a skin not there prints so and wears `baseskin`'s; with that not there either
// the skin fails and is not read again
#[test]
fn a_missing_skin_wears_the_base() {
    let mut disk = Disk {
        absent: vec!["skins/tf_scout.pcx"],
        ..Disk::default()
    };
    disk.files.insert("skins/base.pcx".to_owned(), small_pcx());
    let (client, events) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\tf_scout");
    assert_eq!(
        printed(&events),
        ["Couldn't load skin skins/tf_scout.pcx\n"]
    );
    let texture = qw(&client).skins.textures[2].clone().unwrap();
    assert!(matches!(texture.source, SkinSource::Pic(pic) if pic.texels()[0] == 5));
    let mut disk = Disk {
        absent: vec!["skins/tf_scout.pcx", "skins/base.pcx"],
        ..Disk::default()
    };
    let (mut client, _) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\tf_scout");
    assert_eq!(
        qw(&client).skins.textures[2].clone().unwrap().source,
        SkinSource::Base
    );
    let at = qw(&client).players[2].skin.unwrap();
    assert_eq!(qw(&client).skins.cache[at].cached, Cached::Failed);
    let mut events = Vec::new();
    assert_eq!(client.skin_cache(at, &mut disk, &mut events), None);
    assert!(events.is_empty(), "a failed skin is not read again");
}

// spec QW-25.3: a skin that is not a PCX prints "Bad skin", one that runs past its file prints
// that it was malformed
#[test]
fn a_skin_that_cannot_be_read_says_why() {
    let mut disk = Disk::default();
    let (_, events) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\junk");
    assert_eq!(printed(&events), ["Bad skin skins/junk.pcx\n"]);
    let mut short = header(0, 3);
    short.push(1);
    disk.files.insert("skins/short.pcx".to_owned(), short);
    let (_, events) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\short");
    assert_eq!(
        printed(&events),
        ["Skin skins/short.pcx was malformed.  You should delete it.\n"]
    );
}

// spec QW-25.3: `noskins 1` reads no skin, and none is read while a skin downloads
#[test]
fn noskins_wears_the_model_skin() {
    let mut disk = Disk::default();
    disk.files.insert("skins/red.pcx".to_owned(), small_pcx());
    let mut client = signed_on();
    client.qw_mut().unwrap().settings.noskins = 1.0;
    read_with(
        &mut client,
        &mut disk,
        userinfo(2, "\\name\\Ranger\\skin\\red"),
    )
    .unwrap();
    assert_eq!(
        qw(&client).skins.textures[2].clone().unwrap().source,
        SkinSource::Base
    );
    client.qw_mut().unwrap().settings.noskins = 2.0;
    client.qw_mut().unwrap().download.kind = super::DownloadType::Skin;
    let mut events = Vec::new();
    assert_eq!(client.skin_cache(0, &mut disk, &mut events), None);
    client.qw_mut().unwrap().download.kind = super::DownloadType::None;
    assert!(client.skin_cache(0, &mut disk, &mut events).is_some());
}

// spec QW-25.4: `skins` checks each named player's skin from the first, downloads one not there,
// then reads them, forgets each player's and asks to begin
// spec QW-25.5: a skin is written under the base directory's `qw/skins/`, whatever the game
// directory
#[test]
fn skins_downloads_a_missing_skin_then_begins() {
    let memory = Rc::new(MemoryFiles::default());
    let mut disk = Disk::default();
    let (mut client, _) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\red");
    client.set_files(Files::new(memory.clone()), "base");
    disk.absent = vec!["skins/red.pcx"];
    let stuffed = Msg::default().byte(SVC_STUFFTEXT).string("skins\n");
    let events = read_with(&mut client, &mut disk, stuffed).unwrap();
    assert_eq!(
        printed(&events),
        ["Checking skins...\n", "Downloading skins/red.pcx...\n"]
    );
    assert_eq!(commands(&events), ["download skins/red.pcx"]);
    let mut chunk = Msg::default().byte(SVC_DOWNLOAD).short(4).byte(100);
    chunk.0.extend([1, 2, 3, 4]);
    disk.absent.clear();
    disk.files.insert("skins/red.pcx".to_owned(), small_pcx());
    let events = read_with(&mut client, &mut disk, chunk).unwrap();
    assert_eq!(memory.file("base/qw/skins/red.pcx").unwrap(), [1, 2, 3, 4]);
    assert_eq!(commands(&events), ["begin 7"]);
    assert_eq!(qw(&client).players[2].skin, None);
    assert!(matches!(qw(&client).skins.cache[0].cached, Cached::Read(_)));
}

// spec QW-25.4: `allskins` makes every player wear the one skin
#[test]
fn allskins_dresses_everyone_alike() {
    let mut disk = Disk::default();
    let (mut client, _) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\red");
    read_with(
        &mut client,
        &mut disk,
        userinfo(3, "\\name\\Two\\skin\\blue"),
    )
    .unwrap();
    let events = client.allskins_command(&[b"allskins".to_vec(), b"demo".to_vec()], &mut disk);
    assert!(printed(&events).contains(&"Checking skins...\n".to_owned()));
    let names: Vec<_> = qw(&client)
        .skins
        .cache
        .iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(names, [b"demo".to_vec()]);
}

// spec QW-25.6: a player's texture is made in their colours, each within 0 and 13, at
// `gl_playermip`, and again when the colours change
#[test]
fn a_player_texture_follows_their_colours() {
    let mut disk = Disk::default();
    disk.files.insert("skins/red.pcx".to_owned(), small_pcx());
    let mut client = signed_on();
    client.qw_mut().unwrap().settings.playermip = 1.0;
    let info = "\\name\\Ranger\\skin\\red\\topcolor\\4\\bottomcolor\\20";
    read_with(&mut client, &mut disk, userinfo(2, info)).unwrap();
    let first = qw(&client).skins.textures[2].clone().unwrap();
    assert_eq!(first.colors, 0x4d);
    assert_eq!(first.mip, 1);
    assert!(matches!(first.source, SkinSource::Pic(_)));
    let info = "\\name\\Ranger\\skin\\red\\topcolor\\-3\\bottomcolor\\2";
    read_with(&mut client, &mut disk, userinfo(2, info)).unwrap();
    let second = qw(&client).skins.textures[2].clone().unwrap();
    assert_eq!(second.colors, 0x02);
    assert_ne!(second.upload, first.upload);
}

// spec QW-25.6: a player with no name gets no texture; a skin named as the userinfo's, without
// case, is forgotten, so the texture is made again
#[test]
fn a_texture_is_made_again_for_the_skin_named() {
    let mut disk = Disk::default();
    let mut client = signed_on();
    read_with(&mut client, &mut disk, userinfo(2, "\\skin\\red")).unwrap();
    assert_eq!(qw(&client).skins.textures[2], None);
    read_with(&mut client, &mut disk, userinfo(2, "\\name\\R\\skin\\red")).unwrap();
    let first = qw(&client).skins.textures[2].clone().unwrap().upload;
    client.qw_mut().unwrap().players[2].skin = Some(0);
    let mut events = Vec::new();
    client.translate_player_skin(2, &mut disk, &mut events);
    assert_ne!(qw(&client).skins.textures[2].clone().unwrap().upload, first);
    client.set_base_skin(b"blue");
    read_with(&mut client, &mut disk, userinfo(3, "\\name\\B")).unwrap();
    let at = qw(&client).players[3].skin.unwrap();
    let upload = qw(&client).skins.textures[3].clone().unwrap().upload;
    client.translate_player_skin(3, &mut disk, &mut events);
    assert_eq!(
        qw(&client).players[3].skin,
        Some(at),
        "baseskin is not the userinfo's"
    );
    assert_eq!(
        qw(&client).skins.textures[3].clone().unwrap().upload,
        upload
    );
}

// spec QW-25.7: a player model drawn for a player with no skin finds one, unless
// `gl_nocolors`; only `progs/player.mdl` is a player's
#[test]
fn drawing_a_player_dresses_them() {
    let mut disk = Disk::default();
    let (mut client, _) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\red");
    assert!(client.is_player_model(ModelIndex::new(2)));
    assert!(!client.is_player_model(ModelIndex::new(3)));
    client.qw_mut().unwrap().players[2].skin = None;
    client.qw_mut().unwrap().settings.nocolors = 1.0;
    let mut events = Vec::new();
    client.draw_player_skin(2, &mut disk, &mut events);
    assert_eq!(qw(&client).players[2].skin, None);
    client.qw_mut().unwrap().settings.nocolors = 0.0;
    client.draw_player_skin(2, &mut disk, &mut events);
    assert_eq!(skin_name(&client, 2), b"red");
    let Wearing::Textures(textures) = qw(&client).wearing() else {
        panic!("a QuakeWorld client wears textures");
    };
    assert!(textures[2].is_some());
}

// spec QW-25.4: a cache filled while the skins are checked starts them again from the first, and
// the check it was in stops there
#[test]
fn a_cache_filled_while_checking_starts_the_check_again() {
    let mut disk = Disk::default();
    let (mut client, _) = wearing(&mut disk, 2, "\\name\\Ranger\\skin\\red");
    let state = client.qw_mut().unwrap();
    state.players[2].skin = None;
    state.skins.cache.clear();
    while state.skins.cache.len() < MAX_CACHED_SKINS {
        state.skins.cache.push(super::Skin {
            name: b"filler".to_vec(),
            cached: Cached::Unread,
        });
    }
    state.download.number = 0;
    let mut events = Vec::new();
    client.skin_next_download(&mut disk, &mut events);
    let checks = printed(&events)
        .iter()
        .filter(|line| *line == "Checking skins...\n")
        .count();
    assert_eq!(checks, 2);
    assert_eq!(
        commands(&events),
        ["begin 7"],
        "one begin, from the check started again"
    );
    assert_eq!(qw(&client).skins.cache.len(), 1);
}
