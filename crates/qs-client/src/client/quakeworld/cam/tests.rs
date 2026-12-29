// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qc_builtins::info::{InfoString, MAX_INFO_STRING};
use qc_vm::convert::float_to_int;
use qs_bsp::{
    BSP_HEADER_LUMPS, BSP_HEADNODE_SLOTS, BSP_NUM_AMBIENTS, Bsp, BspVersion, ClipNode, Leaf, Lump,
    Model, Node, Plane,
};
use qs_sim::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, CONTENTS_WATER, Collision};
use qs_sim::protocol::quakeworld::{CLC_STRINGCMD, CLC_TMOVE, MAX_CLIENTS};
use qs_sim::quakeworld_client::{MoveCmd, NetAdr, Netchan, Shown, Side};
use qs_units::Vec3;

use super::{BUTTON_ATTACK, BUTTON_JUMP, CamMode, Lock, Moves};
use crate::client::quakeworld::send::ViewCmd;
use crate::client::quakeworld::{QuakeWorld, Role, Stage};
use crate::client::{Event, Score};
use crate::hud::Autocam;

/// The bytes of a packet's header the client sends: its sequence, its acknowledgement and its
/// qport.
const HEADER: usize = 10;
/// Where the followed player stands.
const PLAYER: [f32; 3] = [0.0, 0.0, 100.0];
/// Where the spectator starts.
const SPECTATOR: [f32; 3] = [0.0, 0.0, 200.0];

/// A map whose player hull has a floor at z = 24 and water past x = 500.
fn room() -> Collision {
    let plane = |normal, dist, plane_type| Plane {
        normal,
        dist,
        plane_type,
        signbits: 0,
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
    Collision::new(&Bsp {
        version: BspVersion::Bsp29,
        format: qs_bsp::BspFormat::Quake,
        lumps: [Lump::default(); BSP_HEADER_LUMPS],
        bytes: &[],
        entity_lump: b"",
        planes: vec![
            plane([0.0, 0.0, 1.0], 0.0, 2),
            plane([0.0, 0.0, 1.0], 24.0, 2),
            plane([1.0, 0.0, 0.0], 500.0, 0),
        ],
        textures: Vec::new(),
        vertexes: Vec::new(),
        visibility: b"",
        nodes: vec![Node {
            planenum: 0,
            children: [-2, -1],
            mins: [0.0; 3],
            maxs: [0.0; 3],
            firstface: 0,
            numfaces: 0,
        }],
        texinfo: Vec::new(),
        faces: Vec::new(),
        lighting: &[],
        clipnodes: vec![
            ClipNode {
                planenum: 1,
                children: [1, CONTENTS_SOLID],
            },
            ClipNode {
                planenum: 2,
                children: [CONTENTS_WATER, CONTENTS_EMPTY],
            },
        ],
        leafs: vec![leaf(CONTENTS_SOLID), leaf(CONTENTS_EMPTY)],
        marksurfaces: Vec::new(),
        edges: Vec::new(),
        surfedges: Vec::new(),
        models: vec![Model {
            mins: [-1000.0; 3],
            maxs: [1000.0; 3],
            origin: [0.0; 3],
            headnode: [0; BSP_HEADNODE_SLOTS],
            visleafs: 0,
            firstface: 0,
            numfaces: 0,
            radius: 0.0,
        }],
    })
}

/// An active spectator in slot 0, and the players `players` names in their slots with their
/// frags; the followed player, slot 1's state, at [`PLAYER`], and the spectator at
/// [`SPECTATOR`], in the room.
fn spectating(players: &[(usize, i32)]) -> (QuakeWorld, Vec<Score>) {
    let mut qw = QuakeWorld::new(0, 0);
    qw.connection.stage = Stage::Active;
    qw.role = Role::Spectator;
    qw.prediction.collision = Some(room());
    qw.set_solid_entities();
    qw.players[0].userinfo = InfoString::of(b"\\*spectator\\1", MAX_INFO_STRING);
    let mut scores = vec![Score::default(); MAX_CLIENTS];
    scores[0].name = b"watcher".to_vec();
    for &(slot, frags) in players {
        scores[slot].name = format!("p{slot}").into_bytes();
        scores[slot].frags = frags;
    }
    let frame = qw.frame_mut(0).unwrap();
    frame.playerstate[0].origin = Vec3::from(SPECTATOR);
    frame.playerstate[1].origin = Vec3::from(PLAYER);
    (qw, scores)
}

/// What the client's reliable message holds, the connection then started again so the next
/// call sees only what is written after this one.
fn reliable(qw: &mut QuakeWorld) -> Vec<u8> {
    let packet = qw
        .connection
        .netchan
        .transmit(&[], 0.0, Shown::default())
        .unwrap();
    qw.connection.netchan = Netchan::setup(Side::Client { qport: 0 }, NetAdr::default(), 0.0);
    packet[HEADER..].to_vec()
}

/// `clc_tmove` and `place`, each coordinate in eighths.
fn tmove(place: [f32; 3]) -> Vec<u8> {
    let mut bytes = vec![CLC_TMOVE];
    for c in place {
        bytes.extend(i16::try_from(float_to_int(c * 8.0)).unwrap().to_le_bytes());
    }
    bytes
}

/// `clc_stringcmd` and `text`.
fn stringcmd(text: &str) -> Vec<u8> {
    let mut bytes = vec![CLC_STRINGCMD];
    bytes.extend(text.as_bytes());
    bytes.push(0);
    bytes
}

/// A command with `buttons` held.
fn pressed(buttons: u8) -> MoveCmd {
    MoveCmd {
        buttons,
        ..MoveCmd::default()
    }
}

// spec QW-19.6: a new press of attack turns the camera on and follows the first player from
// `spec_track`, and does so again each command it has no place; attack held does nothing; a
// second press turns it off with the view's angles, uncut
// spec QW-19.3: `Cam_Lock` sends `ptrack <n>`, `Cam_Unlock` `ptrack`
#[test]
fn attack_turns_the_camera_on_and_off() {
    let (mut qw, scores) = spectating(&[(2, 0)]);
    let view = [1.5, 2.5, 0.0];
    let mut cmd = pressed(BUTTON_ATTACK);
    assert_eq!(qw.cam_finish_move(&mut cmd, view, &scores), None);
    assert_eq!(qw.cam.bar(), Autocam::Track(2));
    assert_eq!(reliable(&mut qw), stringcmd("ptrack 2"));
    assert_eq!(qw.cam_finish_move(&mut cmd, view, &scores), None);
    assert_eq!(reliable(&mut qw), b"", "attack held");
    let mut cmd = pressed(0);
    qw.cam_finish_move(&mut cmd, view, &scores);
    assert_eq!(reliable(&mut qw), stringcmd("ptrack 2"), "no place yet");
    let mut cmd = pressed(BUTTON_ATTACK);
    qw.cam_finish_move(&mut cmd, view, &scores);
    assert_eq!(cmd.angles, view);
    assert_eq!(qw.cam.bar(), Autocam::Free);
    assert_eq!(reliable(&mut qw), stringcmd("ptrack"));
}

// spec QW-19.6: with no player to follow, "No target found ..." and the camera off; nothing
// for a player or a client not yet active
#[test]
fn no_target_is_found_among_spectators() {
    let (mut qw, scores) = spectating(&[]);
    let mut cmd = pressed(BUTTON_ATTACK);
    assert_eq!(
        qw.cam_finish_move(&mut cmd, [0.0; 3], &scores),
        Some(Event::Print(b"No target found ...\n".to_vec()))
    );
    assert_eq!(qw.cam.autocam, CamMode::None);
    assert_eq!(reliable(&mut qw), b"");
    let (mut qw, scores) = spectating(&[(1, 0)]);
    qw.role = Role::Player;
    qw.cam_finish_move(&mut pressed(BUTTON_ATTACK), [0.0; 3], &scores);
    assert_eq!(qw.cam.autocam, CamMode::None);
    qw.role = Role::Spectator;
    qw.connection.stage = Stage::OnServer;
    qw.cam_finish_move(&mut pressed(BUTTON_ATTACK), [0.0; 3], &scores);
    assert_eq!(qw.cam.autocam, CamMode::None);
}

// spec QW-19.6: a placed camera moves to the next player on a new press of jump, round past
// the last slot, and not again until jump is let go
#[test]
fn jump_moves_to_the_next_player() {
    let (mut qw, scores) = spectating(&[(1, 0), (3, 0)]);
    qw.cam.autocam = CamMode::Track;
    qw.cam.spec_track = 1;
    qw.cam.locked = Lock::Locked;
    qw.cam_finish_move(&mut pressed(0), [0.0; 3], &scores);
    assert_eq!(reliable(&mut qw), b"", "placed, no jump");
    qw.cam_finish_move(&mut pressed(BUTTON_JUMP), [0.0; 3], &scores);
    assert_eq!(reliable(&mut qw), stringcmd("ptrack 3"));
    qw.cam.locked = Lock::Locked;
    qw.cam_finish_move(&mut pressed(BUTTON_JUMP), [0.0; 3], &scores);
    assert_eq!(reliable(&mut qw), b"", "don't pogo stick");
    qw.cam_finish_move(&mut pressed(0), [0.0; 3], &scores);
    qw.cam_finish_move(&mut pressed(BUTTON_JUMP), [0.0; 3], &scores);
    assert_eq!(
        reliable(&mut qw),
        stringcmd("ptrack 1"),
        "round past the last"
    );
}

// spec QW-19.5: `cl_hightrack` follows the first player with the most frags, a placed camera
// only for more than its own player's; with none it turns the camera off
#[test]
fn hightrack_follows_the_most_frags() {
    let (mut qw, mut scores) = spectating(&[(1, 5), (2, 9), (3, 9)]);
    qw.settings.hightrack = 1.0;
    qw.cam.autocam = CamMode::Track;
    qw.check_high_target(&scores);
    assert_eq!(reliable(&mut qw), stringcmd("ptrack 2"));
    qw.cam.locked = Lock::Locked;
    scores[3].frags = 9;
    qw.check_high_target(&scores);
    assert_eq!(reliable(&mut qw), b"", "no more than its own");
    scores[1].frags = 20;
    qw.check_high_target(&scores);
    assert_eq!(reliable(&mut qw), stringcmd("ptrack 1"));
    for score in &mut scores[1..4] {
        score.name.clear();
    }
    qw.check_high_target(&scores);
    assert_eq!(reliable(&mut qw), stringcmd("ptrack"));
    assert_eq!(qw.cam.autocam, CamMode::None);
}

// spec QW-19.4: the nearest place the spectator can see, of those 32 to 800 units from the
// player and not in water, is where the camera goes
// spec QW-19.2: the spectator is moved there at once, the server told, looking at the
// player, its moves stopped
#[test]
fn the_camera_watches_from_the_nearest_place_it_can_see() {
    let (mut qw, scores) = spectating(&[(1, 0)]);
    qw.cam.autocam = CamMode::Track;
    qw.cam.spec_track = 1;
    let mut viewangles = [0.0; 3];
    assert_eq!(
        qw.cam_track(&scores, &mut viewangles).unwrap(),
        Moves::Stopped
    );
    assert_eq!(qw.cam.locked, Lock::Locked);
    // Forward and down to the floor, `DIST_EPSILON` above it: the other places are further or
    // in water.
    assert_eq!(
        qw.cam.desired_position,
        Vec3::new(75.968_75, 0.0, 24.031_25)
    );
    // 45 degrees down from the player's.
    assert_eq!(viewangles, [-45.0, 180.0, 0.0]);
    let own = qw.frame(0).unwrap().playerstate[0].origin;
    assert_eq!(own, qw.cam.desired_position);
    assert_eq!(reliable(&mut qw), tmove(qw.cam.desired_position.get()));
    // Within 16 units the server is not told.
    qw.connection.realtime = 0.05;
    qw.cam_track(&scores, &mut viewangles).unwrap();
    assert_eq!(reliable(&mut qw), b"");
}

// spec QW-19.2: a player out of the camera's sight is waited for a tenth of a second before a
// new place is found
#[test]
fn a_lost_player_is_waited_for() {
    let (mut qw, scores) = spectating(&[(1, 0)]);
    qw.cam.autocam = CamMode::Track;
    qw.cam.spec_track = 1;
    qw.cam.locked = Lock::Locked;
    // Under the floor, out of the player's sight.
    let hidden = [0.0, 0.0, 0.0];
    qw.cam.desired_position = Vec3::from(hidden);
    qw.connection.realtime = 1.0;
    qw.cam.lastviewtime = 0.95;
    qw.cam_track(&scores, &mut [0.0; 3]).unwrap();
    assert_eq!(qw.cam.desired_position, Vec3::from(hidden));
    assert_eq!(qw.cam.lastviewtime, 0.95);
    qw.cam.lastviewtime = 0.85;
    qw.cam_track(&scores, &mut [0.0; 3]).unwrap();
    assert_ne!(qw.cam.desired_position, Vec3::from(hidden));
    assert_eq!(qw.cam.lastviewtime, 1.0);
}

// spec QW-19.2: a placed camera whose player is gone is unplaced and turned off, the moves
// kept; a player's command is left alone
// spec QW-19.9: with no world, nothing past the first checks
#[test]
fn a_camera_whose_player_left_turns_off() {
    let (mut qw, mut scores) = spectating(&[(1, 0)]);
    qw.cam.autocam = CamMode::Track;
    qw.cam.spec_track = 1;
    qw.cam.locked = Lock::Locked;
    scores[1].name.clear();
    assert_eq!(qw.cam_track(&scores, &mut [0.0; 3]).unwrap(), Moves::Kept);
    assert_eq!((qw.cam.autocam, qw.cam.locked), (CamMode::None, Lock::Free));
    assert_eq!(reliable(&mut qw), stringcmd("ptrack"));
    let (mut qw, scores) = spectating(&[(1, 0)]);
    qw.cam.autocam = CamMode::Track;
    qw.cam.spec_track = 1;
    qw.role = Role::Player;
    assert_eq!(qw.cam_track(&scores, &mut [0.0; 3]).unwrap(), Moves::Kept);
    qw.role = Role::Spectator;
    qw.prediction.collision = None;
    assert_eq!(qw.cam_track(&scores, &mut [0.0; 3]).unwrap(), Moves::Kept);
    assert_eq!(qw.cam.locked, Lock::Free);
}

// spec QW-19.2: under `cl_chasecam` the spectator takes the player's place, view and weapon
// frame, the server told only when it moved
// spec QW-19.8: the player looked from is not drawn and the weapon is; a spectator otherwise
// sees no weapon, a player always
#[test]
fn chasecam_looks_from_the_players_eyes() {
    let (mut qw, scores) = spectating(&[(1, 0), (2, 0)]);
    qw.settings.chasecam = 1.0;
    qw.cam.autocam = CamMode::Track;
    qw.cam.spec_track = 1;
    assert!(!qw.cam_draw_view_model());
    let player = &mut qw.frame_mut(0).unwrap().playerstate[1];
    player.viewangles = [10.0, 20.0, 0.0];
    player.weaponframe = 4;
    let mut viewangles = [0.0; 3];
    qw.cam_track(&scores, &mut viewangles).unwrap();
    assert_eq!(viewangles, [10.0, 20.0, 0.0]);
    let own = qw.frame(0).unwrap().playerstate[0];
    assert_eq!((own.origin, own.weaponframe), (Vec3::from(PLAYER), 4));
    assert_eq!(reliable(&mut qw), tmove(PLAYER));
    qw.cam_track(&scores, &mut viewangles).unwrap();
    assert_eq!(reliable(&mut qw), b"", "already there");
    assert!(!qw.cam_draw_player(1));
    assert!(qw.cam_draw_player(2));
    assert!(qw.cam_draw_view_model());
    qw.settings.chasecam = 0.0;
    assert!(qw.cam_draw_player(1));
    assert!(!qw.cam_draw_view_model());
    qw.role = Role::Player;
    assert!(qw.cam_draw_view_model());
}

// spec QW-19.1: the camera lasts from level to level
// spec QW-19.7: a disconnect turns it off and follows slot 0, its place kept
#[test]
fn a_disconnect_resets_the_camera() {
    let (mut qw, _) = spectating(&[(1, 0)]);
    qw.cam.autocam = CamMode::Track;
    qw.cam.spec_track = 3;
    qw.cam.locked = Lock::Locked;
    let cam = qw.cam;
    assert_eq!(qw.cleared().cam, cam);
    qw.cam.reset();
    assert_eq!(qw.cam.bar(), Autocam::Free);
    assert_eq!(qw.cam.spec_track, 0);
    assert_eq!(qw.cam.locked, Lock::Locked);
}

// spec QW-19.2: the first two commands of a level carry the view from before the camera moved
// it, later ones the view after; the camera's stopped moves are 0
#[test]
fn a_stopped_command_carries_the_cameras_view() {
    let (mut qw, _) = spectating(&[]);
    qw.connection.pending.forward = 200.0;
    let view = ViewCmd {
        base: [5.0, 6.0, 0.0],
        viewangles: [90.0, 180.0, 0.0],
        moves: Moves::Stopped,
    };
    let first = qw.finish_move(view, 0.1);
    assert_eq!((first.angles, first.moves), ([5.0, 6.0, 0.0], [0; 3]));
    qw.finish_move(view, 0.1);
    let third = qw.finish_move(view, 0.1);
    assert_eq!((third.angles, third.moves), ([90.0, 180.0, 0.0], [0; 3]));
    let kept = qw.finish_move(
        ViewCmd {
            moves: Moves::Kept,
            ..view
        },
        0.1,
    );
    assert_eq!(kept.moves, [200, 0, 0]);
}
