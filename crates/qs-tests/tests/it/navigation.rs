// SPDX-License-Identifier: GPL-3.0-or-later

//! Moves between the areas of a room (NAV-2, NAV-3), tried in `qs-sim` by a player that the room's own
//! QuakeC plays: a floor from x -512 to 0, and east of it what each test puts there.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap, panic or index is a failed test"
)]

use std::rc::Rc;

use qc_progs::Progs;
use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Item, MapFile, Surface, TexDef};
use qs_nav::{Areas, Making, Move, Mover, Travel, Trial, proposed, tried};
use qs_sim::{ClientId, LoadOptions, World};
use qs_units::{DBounds, DVec3};

use crate::shape_stairs::{FRAME, progs_of};

/// A player that jumps as id's `PlayerJump` does: on the ground, with the button let go since.
const GAME: &str = "\
void(entity e, vector o) setorigin = #2;
void(entity e, string m) setmodel = #3;
void(entity e, vector min, vector max) setsize = #4;
entity(entity start, .string fld, string match) find = #18;
string(string s) precache_model = #20;
void() main = {};
void() StartFrame = {};
void() PlayerPostThink = {};
void() ClientKill = {};
void() ClientConnect = {};
void() ClientDisconnect = {};
void() SetNewParms = {};
void() SetChangeParms = {};
void() worldspawn = { precache_model(\"progs/player.mdl\"); };
void() info_player_start = {};
void() PutClientInServer = {
    local entity spot;
    spot = find(world, classname, \"info_player_start\");
    self.classname = \"player\";
    self.health = 100;
    self.takedamage = 2;
    self.flags = 8 + 4096;
    self.solid = 3;
    self.movetype = 3;
    self.view_ofs = '0 0 22';
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, spot.origin);
};
void() PlayerPreThink = {
    if (!self.button2) {
        self.flags = self.flags | 4096;
        return;
    }
    if (!(self.flags & 512) || !(self.flags & 4096))
        return;
    self.flags = self.flags - 4096;
    self.flags = self.flags - 512;
    self.velocity_z = self.velocity_z + 270;
};
";

/// The room, compiled: 1024 long, 256 wide, with a pit 256 deep wherever `east` leaves no floor.
fn room(east: &[([f64; 2], f64)]) -> Vec<u8> {
    let mut file = MapFile::parse(
        b"{\n\"classname\" \"worldspawn\"\n}\n\
          {\n\"classname\" \"info_player_start\"\n\"origin\" \"-400 0 32\"\n}\n",
    )
    .unwrap();
    let rock = Surface {
        texture: b"rock".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    };
    let cuboid = |min: [f64; 3], max: [f64; 3]| {
        let bounds = DBounds::new(DVec3::from_array(min), DVec3::from_array(max));
        Brush::cuboid(bounds, &rock).unwrap()
    };
    let mut brushes = vec![
        cuboid([-528.0, -144.0, -272.0], [528.0, 144.0, -256.0]),
        cuboid([-528.0, -144.0, 256.0], [528.0, 144.0, 272.0]),
        cuboid([-528.0, -144.0, -256.0], [-512.0, 144.0, 256.0]),
        cuboid([512.0, -144.0, -256.0], [528.0, 144.0, 256.0]),
        cuboid([-512.0, -144.0, -256.0], [512.0, -128.0, 256.0]),
        cuboid([-512.0, 128.0, -256.0], [512.0, 144.0, 256.0]),
        cuboid([-512.0, -128.0, -256.0], [0.0, 128.0, 0.0]),
    ];
    for &([from, to], top) in east {
        brushes.push(cuboid([from, -128.0, -256.0], [to, 128.0, top]));
    }
    file.entities[0]
        .items
        .extend(brushes.into_iter().map(Item::Brush));
    let compiled = qs_map_bsp::Compiler::default().compile(&file.to_bytes(), None);
    compiled.unwrap().bsp
}

/// The room's game with its player standing in it, and the moves proposed in the room.
fn played(progs: &Progs<'_>, bsp: &[u8]) -> (World, Vec<Move>) {
    let bsp = Bsp::read(bsp, BspLoader::default()).unwrap();
    let files = Rc::new(|_: &str| None);
    let mut world = World::load(progs, "room", &bsp, files, LoadOptions::default()).unwrap();
    world.settle(progs).unwrap();
    world.connect(progs).unwrap();
    for _ in 0..36 {
        world.frame(progs, FRAME).unwrap();
        drop(world.take_messages(ClientId::FIRST));
    }
    let moves = proposed(&Areas::of(&bsp).unwrap(), &world.motion());
    (world, moves)
}

/// The moves of `travel` that go east from the west floor, whose edge a player's middle, 16 from the
/// side of its box, meets a ledge before and leaves a drop after.
fn over(moves: &[Move], travel: Travel) -> Vec<Move> {
    let east = |made: &&Move| made.start.x() < 17.0 && made.end.x() > made.start.x() + 1.0;
    let of_kind = moves.iter().filter(|made| made.travel == travel);
    of_kind.filter(east).copied().collect()
}

// spec NAV-2.1, NAV-2.2, NAV-2.3, NAV-3.2, NAV-3.4, NAV-3.5: a step is walked up, a ledge a jump
// reaches is jumped onto, and a player falls off an edge onto the floor below; each works in the game,
// and none is proposed onto a ledge no jump reaches
#[test]
fn a_step_a_ledge_and_a_drop_are_each_got_over_in_their_way() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (top, travel) in [
        (16.0, Travel::Walk),
        (40.0, Travel::Jump),
        (-100.0, Travel::Fall),
    ] {
        let (world, moves) = played(&progs, &room(&[([0.0, 512.0], top)]));
        let found = over(&moves, travel);
        assert!(!found.is_empty(), "{top}: {moves:?}");
        for made in found {
            let trial = tried(&world, &progs, ClientId::FIRST, &made);
            assert!(
                matches!(trial, Trial::Made(time) if time < 3.0),
                "{top}: {trial:?} {made:?}"
            );
        }
    }
    let (_, moves) = played(&progs, &room(&[([0.0, 512.0], 60.0)]));
    let up = moves
        .iter()
        .filter(|made| made.end.z() > 60.0 && made.start.z() < 60.0);
    assert_eq!(up.count(), 0);
}

// spec NAV-2.4, NAV-3.3, NAV-3.4, NAV-3.6: a pit 160 across is leapt from the floor's edge at a run, and
// one 300 across is proposed no leap over
#[test]
fn a_pit_is_leapt_when_a_running_jump_clears_it() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (world, moves) = played(&progs, &room(&[([160.0, 512.0], 0.0)]));
    let leaps = over(&moves, Travel::Leap);
    let made = leaps
        .iter()
        .filter(|leap| leap.end.z() > 0.0)
        .filter(|leap| matches!(tried(&world, &progs, ClientId::FIRST, leap), Trial::Made(_)));
    assert!(made.count() > 0, "{leaps:?}");
    let (_, moves) = played(&progs, &room(&[([300.0, 512.0], 0.0)]));
    let mut far = over(&moves, Travel::Leap);
    far.retain(|leap| leap.end.z() > 0.0);
    assert_eq!(far, [], "one into the pit is no way over it");
}

// spec NAV-3.6: a trial leaves the game it was copied from as it was, and says where the player ended
// when it does not make the move, as a walk over a pit
#[test]
fn a_trial_changes_nothing_and_says_where_the_player_ended() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (world, moves) = played(&progs, &room(&[([160.0, 512.0], 0.0)]));
    let before = Mover::of(&world, &progs, ClientId::FIRST).unwrap();
    let leaps = over(&moves, Travel::Leap);
    let leap = *leaps.iter().find(|leap| leap.end.z() > 0.0).unwrap();
    let walk = Move {
        travel: Travel::Walk,
        ..leap
    };
    let trial = tried(&world, &progs, ClientId::FIRST, &walk);
    let Trial::Missed(ended) = trial else {
        panic!("{trial:?}");
    };
    assert!(ended.z() < -200.0, "at the pit's bottom: {ended:?}");
    assert_eq!(Mover::of(&world, &progs, ClientId::FIRST), Some(before));
}

// spec NAV-3.6: a move whose start is in something solid is not tried, as the game puts the player back
// where it was before
#[test]
fn a_move_that_starts_in_solid_is_not_tried() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (world, moves) = played(&progs, &room(&[([0.0, 512.0], 16.0)]));
    let step = over(&moves, Travel::Walk)[0];
    let buried = Move {
        start: step.end.with_z(step.end.z() - 24.0),
        ..step
    };
    let trial = tried(&world, &progs, ClientId::FIRST, &buried);
    assert_eq!(trial, Trial::Untried);
}

// spec NAV-3.1, NAV-3.2: the routine that tried a move makes it for the player in the game, from where
// that stands
#[test]
fn a_move_is_made_in_the_game_as_it_was_tried() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (mut world, moves) = played(&progs, &room(&[([0.0, 512.0], 40.0)]));
    let jump = over(&moves, Travel::Jump)[0];
    let mut making = Making::new(jump);
    assert_eq!(making.made(), &jump);
    let made = (0..400).any(|_| {
        let me = Mover::of(&world, &progs, ClientId::FIRST).unwrap();
        world.set_command(ClientId::FIRST, making.command(&me));
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(ClientId::FIRST));
        making.is_made(&Mover::of(&world, &progs, ClientId::FIRST).unwrap())
    });
    assert!(made, "{:?}", Mover::of(&world, &progs, ClientId::FIRST));
}
