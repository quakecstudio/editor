// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeSpasm's developer statistics as the client takes them (VIEW-7.9 to VIEW-7.13).

use qs_bsp::{
    BSP_HEADER_LUMPS, BSP_HEADNODE_SLOTS, BSP_NUM_AMBIENTS, Bsp, BspVersion, Leaf, Lump, Model,
    Node, Plane,
};
use qs_mdl::mdl::{MDL_MAGIC, MDL_VERSION, Mdl};
use qs_mdl::spr::{Sprite, SpriteHeader};
use qs_sim::collision::Collision;
use qs_sim::{PacketSize, ServerCounts};
use qs_units::Vec3;

use super::{connected, datagram, frame, msg, serverinfo, update};
use crate::{
    CLIENT_SIGNONS, Client, DevStat, DevStats, Event, Layout, MissionPacks, ModelInfo, ScreenPic,
    ScreenSettings,
};

/// `svc_temp_entity` `TE_LIGHTNING1` from entity `ent`, 30 units long: one segment.
fn bolt(ent: i32) -> Vec<u8> {
    let mut m = msg();
    m.write_byte(23);
    m.write_byte(5);
    m.write_short(ent);
    for coord in [0.0, 0.0, 0.0, 30.0, 0.0, 0.0] {
        m.write_coord(coord);
    }
    m.take()
}

/// `svc_signonnum` `n`.
fn signon(n: i32) -> Vec<u8> {
    let mut m = msg();
    m.write_byte(25);
    m.write_byte(n);
    m.take()
}

/// The counts the client holds now.
fn counts(client: &Client) -> [(i32, i32); 7] {
    let stats = client.dev_stats();
    DevStat::ALL.map(|stat| (stats.current.get(stat), stats.peak.get(stat)))
}

// spec VIEW-7.10: each frame takes the visible entities, the temporary ones among them, the
// beams and the lights alive, and keeps each one's peak; a new map zeroes them
#[test]
fn a_frame_takes_the_clients_counts() {
    let mut client = connected();
    let player = update(1, Some([0.0; 3]), None, None, None, Some(2), false);
    frame(&mut client, 0.1, &[datagram(0.1, &[player]), bolt(1)]);
    let visible = i32::try_from(client.scene().entities.len()).unwrap();
    let stats = client.dev_stats();
    assert_eq!(stats.current.get(DevStat::Visedicts), visible);
    assert_eq!(stats.current.get(DevStat::Tempents), 1, "one segment");
    assert_eq!(stats.current.get(DevStat::Beams), 1);
    assert_eq!(stats.current.get(DevStat::Dlights), 1, "the muzzle flash");
    frame(&mut client, 1.0, &[datagram(1.1, &[])]);
    let stats = client.dev_stats();
    for stat in [DevStat::Tempents, DevStat::Beams, DevStat::Dlights] {
        assert_eq!(stats.current.get(stat), 0, "{stat:?} gone");
        assert_eq!(stats.peak.get(stat), 1, "{stat:?} peak kept");
    }
    frame(&mut client, 0.0, &[serverinfo(&["maps/test.bsp"], &[])]);
    assert_eq!(client.dev_stats(), DevStats::default());
}

// spec VIEW-7.11: the server's edicts are taken only once the client is fully signed on;
// each datagram is taken in turn
#[test]
fn the_servers_counts_wait_for_the_signon() {
    let mut client = connected();
    let server = ServerCounts {
        edicts: Some(5),
        max_edicts: 600,
        packets: vec![
            PacketSize {
                size: 40,
                max: 1024,
            },
            PacketSize {
                size: 30,
                max: 1024,
            },
        ],
    };
    client.record_server(&server);
    assert_eq!(counts(&client)[0], (0, 0), "signon 3");
    assert_eq!(
        counts(&client)[1],
        (30, 40),
        "the last datagram, the largest peak"
    );
    frame(&mut client, 0.0, &[signon(CLIENT_SIGNONS)]);
    client.record_server(&server);
    assert_eq!(counts(&client)[0], (5, 5));
    client.record_server(&ServerCounts::default());
    assert_eq!(counts(&client)[0], (5, 5), "no frame ran: nothing taken");
}

// spec VIEW-7.13: a count past its limit prints its warning once, coloured, and only with
// developer set
#[test]
fn a_warning_prints_only_for_a_developer() {
    let past = ServerCounts {
        edicts: Some(601),
        max_edicts: 600,
        packets: Vec::new(),
    };
    let warnings = |developer: f32| {
        let mut client = connected();
        frame(&mut client, 0.0, &[signon(CLIENT_SIGNONS)]);
        client.set_screen_settings(ScreenSettings {
            developer,
            ..ScreenSettings::default()
        });
        client.record_server(&past);
        let first = frame(&mut client, 0.0, &[]);
        client.record_server(&past);
        let again = frame(&mut client, 0.0, &[]);
        (first, again)
    };
    let (first, again) = warnings(0.0);
    assert!(!first.iter().any(|e| matches!(e, Event::Print(_))));
    assert!(again.is_empty());
    let (first, again) = warnings(1.0);
    assert_eq!(
        first,
        [Event::Print(
            b"\x02Warning: 601 edicts exceeds standard limit of 600 (max = 600).\n".to_vec()
        )]
    );
    assert!(again.is_empty(), "once");
}

// spec VIEW-7.9: the counts are drawn only in QuakeSpasm's layout with devstats set
#[test]
fn the_counts_are_drawn_with_devstats() {
    let screen = |layout: Layout, devstats: f32| {
        let mut client = connected();
        client.set_layout(layout);
        client.set_screen_settings(ScreenSettings {
            devstats,
            ..ScreenSettings::default()
        });
        client.hud([640, 480], crate::KeyDest::Game).screen
    };
    let drawn = screen(Layout::QuakeSpasm, 1.0);
    assert!(drawn.iter().any(|p| matches!(p, ScreenPic::DevStats(_))));
    assert!(
        !screen(Layout::QuakeSpasm, 0.0)
            .iter()
            .any(|p| matches!(p, ScreenPic::DevStats(_)))
    );
    assert!(
        !screen(Layout::GlQuake, 1.0)
            .iter()
            .any(|p| matches!(p, ScreenPic::DevStats(_)))
    );
}

/// A map split at x = 0 into two open leaves above a solid one below z = 0, with brush model
/// `*1` from (-10, -10, 10) to (10, 10, 20) as `Mod_LoadSubmodels` keeps it.
pub(crate) fn halves() -> Bsp<'static> {
    let plane = |normal, dist, plane_type| Plane {
        normal,
        dist,
        plane_type,
        signbits: 0,
    };
    let node = |planenum, children| Node {
        planenum,
        children,
        mins: [0.0; 3],
        maxs: [0.0; 3],
        firstface: 0,
        numfaces: 0,
    };
    let leaf = |contents| Leaf {
        contents,
        visofs: -1,
        mins: [0.0; 3],
        maxs: [0.0; 3],
        firstmarksurface: 0,
        nummarksurfaces: 0,
        ambient_level: [0; BSP_NUM_AMBIENTS],
    };
    let model = |mins, maxs| Model {
        mins,
        maxs,
        origin: [0.0; 3],
        headnode: [0; BSP_HEADNODE_SLOTS],
        visleafs: 0,
        firstface: 0,
        numfaces: 0,
        radius: 0.0,
    };
    Bsp {
        version: BspVersion::Bsp29,
        format: qs_bsp::BspFormat::Quake,
        lumps: [Lump::default(); BSP_HEADER_LUMPS],
        bytes: &[],
        entity_lump: b"",
        planes: vec![
            plane([0.0, 0.0, 1.0], 0.0, 2),
            plane([1.0, 0.0, 0.0], 0.0, 0),
        ],
        textures: Vec::new(),
        vertexes: Vec::new(),
        visibility: b"",
        nodes: vec![node(0, [1, -1]), node(1, [-2, -3])],
        texinfo: Vec::new(),
        faces: Vec::new(),
        lighting: &[],
        clipnodes: Vec::new(),
        leafs: vec![leaf(-2), leaf(-1), leaf(-1)],
        marksurfaces: Vec::new(),
        edges: Vec::new(),
        surfedges: Vec::new(),
        models: vec![
            model([-100.0; 3], [100.0; 3]),
            model([-10.0, -10.0, 10.0], [10.0, 10.0, 20.0]),
        ],
    }
}

/// `svc_spawnstatic` of model `model` at `origin`.
fn spawn_static(model: i32, origin: [f32; 3]) -> Vec<u8> {
    let mut m = msg();
    m.write_byte(20);
    m.write_byte(model);
    m.write_byte(0);
    m.write_byte(0);
    m.write_byte(0);
    for coord in origin {
        m.write_coord(coord);
        m.write_angle(0.0);
    }
    m.take()
}

// spec VIEW-7.12: the static entities' efrags are each one's open leaves of the world, from
// its model's box at its origin, a brush model's from the world; taken once the signon
// reaches 2
#[test]
fn static_entities_take_their_efrags() {
    let mut client = Client::new(MissionPacks::Standard);
    let models = ["maps/test.bsp", "*1", "progs/t.mdl"];
    frame(&mut client, 0.0, &[serverinfo(&models, &[]), signon(1)]);
    client.set_collision(Collision::new(&halves()));
    // `*1` over x = 0 is in both halves; the alias model's box is a point.
    frame(
        &mut client,
        0.0,
        &[spawn_static(2, [0.0; 3]), spawn_static(3, [5.0, 0.0, 5.0])],
    );
    assert_eq!(counts(&client)[3], (0, 0), "signon 1: not taken");
    frame(&mut client, 0.0, &[signon(2)]);
    assert_eq!(counts(&client)[3], (3, 3));
    // Below the floor, in the solid leaf: none.
    frame(&mut client, 0.0, &[spawn_static(3, [5.0, 0.0, -50.0])]);
    assert_eq!(counts(&client)[3], (3, 3));
    frame(&mut client, 0.0, &[spawn_static(2, [-50.0, 0.0, 0.0])]);
    assert_eq!(counts(&client)[3], (4, 4));
}

/// An `.mdl` of one frame group whose poses are each one vertex of `poses`, with the header's
/// `scale` and `scale_origin`.
fn posed_mdl(scale: [f32; 3], origin: [f32; 3], poses: &[[u8; 3]]) -> Vec<u8> {
    let mut out = Vec::new();
    let int = |out: &mut Vec<u8>, v: i32| out.extend(v.to_le_bytes());
    let float = |out: &mut Vec<u8>, v: f32| out.extend(v.to_le_bytes());
    out.extend(MDL_MAGIC);
    int(&mut out, MDL_VERSION);
    for v in scale.into_iter().chain(origin).chain([1.0, 0.0, 0.0, 0.0]) {
        float(&mut out, v);
    }
    for v in [1, 4, 4, 1, 1, 1, 0, 0] {
        int(&mut out, v);
    }
    float(&mut out, 1.0);
    int(&mut out, 0);
    out.extend([0; 16]);
    for v in [0, 0, 0, 1, 0, 0, 0] {
        int(&mut out, v);
    }
    int(&mut out, 1);
    int(&mut out, i32::try_from(poses.len()).unwrap());
    out.extend([0, 0, 0, 0, 255, 255, 255, 0]);
    for _ in poses {
        float(&mut out, 0.1);
    }
    for [x, y, z] in poses {
        out.extend([0, 0, 0, 0, 255, 255, 255, 0]);
        out.extend([b'f'; 16]);
        out.extend([*x, *y, *z, 0]);
    }
    out
}

// spec VIEW-7.12: an alias model's box is every pose's vertices scaled and moved; a sprite's
// the halves of its largest frame, divided as ints
#[test]
fn models_take_quakespasms_boxes() {
    let bytes = posed_mdl([2.0, 1.0, 0.5], [-1.0, 0.0, 4.0], &[[1, 9, 4], [5, 2, 8]]);
    let info = ModelInfo::alias(&Mdl::read(&bytes).unwrap());
    assert_eq!(
        info.bounds,
        qs_units::Bounds::new(Vec3::new(1.0, 2.0, 6.0), Vec3::new(9.0, 9.0, 8.0))
    );
    let sprite = |width, height| {
        ModelInfo::sprite(&Sprite {
            header: SpriteHeader {
                sprite_type: 0,
                bounding_radius: 0.0,
                width,
                height,
                numframes: 1,
                beam_length: 0.0,
                sync_type: 0,
            },
            frames: Vec::new(),
        })
        .bounds
    };
    assert_eq!(
        sprite(5, 8),
        qs_units::Bounds::new(Vec3::new(-2.0, -2.0, -4.0), Vec3::new(2.0, 2.0, 4.0))
    );
    assert_eq!(
        sprite(-3, 0),
        qs_units::Bounds::new(Vec3::new(1.0, 1.0, 0.0), Vec3::new(-1.0, -1.0, 0.0))
    );
    assert_eq!(ModelInfo::brush().bounds, qs_units::Bounds::at(Vec3::ZERO));
}
