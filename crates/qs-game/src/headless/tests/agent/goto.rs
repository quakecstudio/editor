// SPDX-License-Identifier: GPL-3.0-or-later

//! `goto` through the headless host's own loop (AGPLAY-4), in Quake, QuakeWorld and Hexen II,
//! on a course of a gap, a pool and a lift compiled for each.

use qc_progs::Game as GameKind;
use qs_bridge::{Answer, ErrorCode, Host as _, Id, check_schema};
use qs_bsp::BspFormat;
use qs_map::geometry::plane;
use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef, TextureLock};
use qs_map_gen::playable::{JUMP, QW_JUMP};
use qs_units::{DBounds, DVec3};
use serde_json::{Value, json};

use super::{Host, HostSpec, settled_as};

/// The course's QuakeC, after `$jump`: the player put at its start, and there again by `kill`, and a lift that rises 128
/// at 128 units a second when a player touches it at the bottom, waits three seconds at the top
/// and comes back down, or turns back where a player is in its way (`plat_crush`), as id's
/// `func_plat` moves (`plats.qc`) with no trigger field of its
/// own, or, with `spawnflags` 32, when one touches a trigger over the far 32 of its length; with
/// 16 it is drawn at its bottom and with 64 it waits at its top until `lift_down` puts it at its
/// bottom or `lift_up` sends it up from there. `shove` adds its `origin` to the player's velocity,
/// `item_thing` is an item to walk to,
/// `monster_thing` a monster that can be hurt, `wall` a box that fills the corridor, `gate`, `veil`
/// and `crate` one that moves away, stops being solid and is removed 12 seconds after it spawns,
/// and `slab` one 192 thick, the item and the slab with a model so the client is sent them;
/// `func_door` with `spawnflags` 8 is a gold key door, which a player's touch moves 384 up
/// when it holds the gold key, as `key_give` makes it;
/// `trigger_multiple` removes the `func_door` when a player touches it, or for one with a `wait`,
/// the first time moves it 192 down and back `wait` seconds later; `pain`
/// hurts the player every quarter second from 0.3 seconds after it spawns, `ambush` hurts it once
/// then and is a monster from then on, `changer` loads the course again then, `doom` kills the
/// player then with no damage sent, and `ender` writes the game's `svc_intermission`
/// (`$intermission`) then; a `trigger_changelevel` writes it when a player touches it.
macro_rules! course_setup {
    ($jump:expr, $intermission:literal) => {
        concat!(
            $jump,
            "void(entity e, string m) setmodel = #3;
entity() spawn = #14;
void(string s) localcmd = #46;
void(entity e) remove = #15;
void(float to, float f) WriteByte = #52;
void(float to, float f) WriteCoord = #56;
void(float to, float f) WriteAngle = #57;
.vector pos1, pos2;
.float state;
entity the_player;
void() setup = { the_player = self; setorigin(self, '-448 0 24'); };
void() ClientKill = { setup(); };
void() shove = { the_player.velocity = the_player.velocity + self.origin; };
void() item_thing = {
    self.solid = 1;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-16 -16 0', '16 16 32');
    setorigin(self, self.origin);
};
void() monster_thing = {
    self.solid = 2;
    self.health = 30;
    self.takedamage = 1;
    self.flags = 32;
    setmodel(self, \"progs/player.mdl\");
    setorigin(self, self.origin);
};
void() wall = {
    self.solid = 2;
    setsize(self, '-8 -128 0', '8 128 256');
    setorigin(self, self.origin);
};
void() hedge = { wall(); self.solid = 3; self.flags = 32; setorigin(self, self.origin); };
void() gate_think = { setorigin(self, self.origin + '0 0 8000'); };
void() gate = { wall(); self.think = gate_think; self.nextthink = time + 12; };
void() veil_think = { self.solid = 0; setorigin(self, self.origin); };
void() veil = { wall(); self.think = veil_think; self.nextthink = time + 12; };
void() crate_think = { remove(self); };
void() crate = { wall(); self.think = crate_think; self.nextthink = time + 12; };
void() mob = { hedge(); self.think = crate_think; self.nextthink = time + 60; };
void() slab = {
    self.solid = 2;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-96 -128 0', '96 128 256');
    setorigin(self, self.origin);
};
.float spawnflags;
void() key_touch = {
    if ((self.items & other.items) == self.items)
        setorigin(self, '0 0 384');
};
void() key_give = { the_player.items = the_player.items | 262144; };
void() func_door = {
    self.solid = 4;
    self.movetype = 7;
    setmodel(self, self.model);
    self.pos2 = '0 0 -64';
    if (self.spawnflags & 1)
        setorigin(self, self.pos2);
    if (self.spawnflags & 8) {
        self.items = 262144;
        self.touch = key_touch;
    }
};
void() func_train = {
    self.solid = 4;
    self.movetype = 7;
    setmodel(self, self.model);
};
entity(entity start, .string fld, string match) find = #18;
.string classname;
void() lift_down = {
    local entity lift;
    lift = find(world, classname, \"func_plat\");
    lift.state = 0;
    setorigin(lift, lift.pos2);
};
void() plat_go_up;
void() lift_up = {
    lift_down();
    self = find(world, classname, \"func_plat\");
    plat_go_up();
};
void() bridge_in = { setorigin(find(world, classname, \"func_door\"), '0 0 0'); };
void() boat_on = {
    setorigin(the_player, the_player.origin + '128 0 0');
    self = find(world, classname, \"func_train\");
    setorigin(self, self.origin + '128 0 0');
};
.float pressed;
void() button_touch = { other.pressed = other.pressed + 1; };
void() button = {
    self.solid = 2;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-8 -32 0', '8 32 64');
    setorigin(self, self.origin);
    self.touch = button_touch;
};
void() pain_think = {
    the_player.dmg_take = 10;
    the_player.dmg_inflictor = self;
    the_player.health = the_player.health - 10;
    self.nextthink = time + 0.25;
};
void() pain = { self.think = pain_think; self.nextthink = time + 0.3; };
void() ambush_think = {
    pain_think();
    self.solid = 2;
    self.health = 30;
    self.takedamage = 1;
    self.flags = 32;
    setmodel(self, \"progs/player.mdl\");
    setorigin(self, self.origin);
};
void() ambush = { self.think = ambush_think; self.nextthink = time + 0.3; };
void() changer_think = { localcmd(\"map course\\n\"); };
void() changer = { self.think = changer_think; self.nextthink = time + 0.3; };
void() doom_think = { the_player.health = 0; };
void() doom = { self.think = doom_think; self.nextthink = time + 0.3; };
void() ender_think = { ",
            $intermission,
            " };
void() ender = { self.think = ender_think; self.nextthink = time + 0.3; };
void() exit_touch = { if (other.classname == \"player\") ender_think(); };
void() trigger_changelevel = {
    self.solid = 1;
    setmodel(self, self.model);
    self.modelindex = 0;
    self.model = \"\";
    self.touch = exit_touch;
};
void() plat_go_down;
void() plat_hit_top = {
    self.velocity = '0 0 0';
    setorigin(self, self.pos1);
    self.state = 1;
    self.think = plat_go_down;
    self.nextthink = self.ltime + 3;
};
void() plat_hit_bottom = {
    self.velocity = '0 0 0';
    setorigin(self, self.pos2);
    self.state = 0;
};
void() plat_go_down = {
    self.state = 2;
    self.velocity = '0 0 -128';
    self.think = plat_hit_bottom;
    self.nextthink = self.ltime + (self.origin_z - self.pos2_z) / 128;
};
void() plat_go_up = {
    self.state = 3;
    self.velocity = '0 0 128';
    self.think = plat_hit_top;
    self.nextthink = self.ltime + (self.pos1_z - self.origin_z) / 128;
};
.float wait;
void() sink_back = { self.velocity = '0 0 0'; setorigin(self, '0 0 0'); self.state = 0; };
void() sink_return = {
    self.state = 0;
    self.velocity = '0 0 40';
    self.think = sink_back;
    self.nextthink = self.ltime - self.origin_z / 40;
};
void() sink_done = {
    self.velocity = '0 0 0';
    setorigin(self, self.pos2);
    if (self.wait >= 0) {
        self.think = sink_return;
        self.nextthink = self.ltime + 1;
    }
};
void() sink_touch = {
    if (other.classname != \"player\" || self.state)
        return;
    self.state = 2;
    self.velocity = '0 0 -40';
    self.think = sink_done;
    self.nextthink = self.ltime + (self.origin_z - self.pos2_z) / 40;
};
void() func_button = {
    self.solid = 4;
    self.movetype = 7;
    setmodel(self, self.model);
    self.pos2 = '0 0 4' - '0 0 1' * self.size_z;
    if (self.health)
        self.takedamage = 1;
    else
        self.touch = sink_touch;
};
void() plat_crush = {
    if (self.state == 3)
        plat_go_down();
    else if (self.state == 2)
        plat_go_up();
};
void() plat_touch = {
    if (other.classname != \"player\")
        return;
    if (self.state == 0)
        plat_go_up();
};
void() plat_center_touch = {
    if (other.classname != \"player\")
        return;
    self = self.enemy;
    if (self.state == 0)
        plat_go_up();
    else if (self.state == 1)
        self.nextthink = self.ltime + 1;
};
void() far_touch = {
    if (other.classname == \"player\" && self.enemy.state == 0) {
        self = self.enemy;
        plat_go_up();
    }
};
// A gate with `again` set opens again at each touch; any other, once, then goes.
.float again;
void() gate_shut = {
    setorigin(self, '0 0 0');
    if (self.again)
        self.state = 0;
    else
        self.state = 2;
};
void() gate_touch = {
    local entity door;
    door = find(world, classname, \"func_door\");
    if (other.classname == \"player\")
        if (door) {
            if (door.wait > 0 && door.state == 0) {
                door.state = 1;
                setorigin(door, '0 0 -192');
                door.think = gate_shut;
                door.nextthink = door.ltime + door.wait;
            } else if (door.state != 1)
                remove(door);
        }
};
// As id's `InitTrigger`: linked by its model, which it then clears.
void() trigger_multiple = {
    self.solid = 1;
    setmodel(self, self.model);
    self.modelindex = 0;
    self.model = \"\";
    self.touch = gate_touch;
};
// A lever names no target: its touch opens the door as the gate's does.
void() func_lever = {
    self.solid = 4;
    self.movetype = 7;
    setmodel(self, self.model);
    self.touch = gate_touch;
};
void() func_plat = {
    self.solid = 4;
    self.movetype = 7;
    setmodel(self, self.model);
    if (self.spawnflags & 16)
        setorigin(self, self.origin + '0 0 128');
    self.blocked = plat_crush;
    self.pos1 = self.origin;
    self.pos2 = self.origin - '0 0 128';
    setorigin(self, self.pos2);
    if (self.spawnflags & 64) {
        self.state = 1;
        setorigin(self, self.pos1);
    }
    if (self.spawnflags & 128) {
        local entity inside;
        inside = spawn();
        inside.solid = 1;
        inside.enemy = self;
        inside.touch = plat_center_touch;
        setsize(inside, self.mins + '25 25 -128', self.maxs - '25 25 -8');
        return;
    }
    if (!(self.spawnflags & 32)) {
        self.touch = plat_touch;
        return;
    }
    local entity far;
    far = spawn();
    far.solid = 1;
    far.enemy = self;
    far.touch = far_touch;
    setsize(far, self.mins + '96 0 -128', self.maxs + '0 0 8');
};
"
        )
    };
}

/// Quake's and Hexen II's jump, which their QuakeC makes as id's `PlayerJump` does
/// (`client.qc`, Hexen II's `client.hc`): jump held on the ground (`FL_ONGROUND`, 512) while
/// `FL_JUMPRELEASED` (4096) is set clears it and `button2` and leaves the ground upward at 270
/// units a second, and a move without jump sets it again.
macro_rules! jump {
    () => {
        "\
.float pogo;
void() PlayerPreThink = {
    if (!self.button2) {
        self.flags = self.flags | 4096;
        return;
    }
    if (!(self.flags & 4096))
        self.pogo = self.pogo + 1;
    if ((self.flags & 512) && (self.flags & 4096)) {
        self.flags = self.flags - 512 - 4096;
        self.button2 = 0;
        self.velocity_z = self.velocity_z + 270;
    }
};
"
    };
}

/// QuakeWorld's jump: its player move jumps in the engine (QW-11), and its QuakeC keeps
/// `FL_JUMPRELEASED` as id's `PlayerPreThink` and `PlayerJump` do (`client.qc`), clearing it and
/// `button2` as the player jumps.
macro_rules! released {
    () => {
        "\
.float pogo;
void() PlayerPreThink = {
    if (!self.button2) {
        self.flags = self.flags | 4096;
        return;
    }
    if (!(self.flags & 4096))
        self.pogo = self.pogo + 1;
    if ((self.flags & 512) && (self.flags & 4096)) {
        self.flags = self.flags - 4096;
        self.button2 = 0;
    }
};
"
    };
}

/// The course of each game, with its setup.
pub(super) const COURSES: [HostSpec; 3] = [
    HostSpec {
        game: GameKind::Quake,
        pack: None,
        listen: None,
        setup: course_setup!(jump!(), "WriteByte(2, 30);"),
    },
    HostSpec {
        game: GameKind::QuakeWorld,
        pack: None,
        listen: None,
        setup: course_setup!(
            released!(),
            "WriteByte(2, 30); WriteCoord(2, 0); WriteCoord(2, 0); WriteCoord(2, 0);
    WriteAngle(2, 0); WriteAngle(2, 0); WriteAngle(2, 0);"
        ),
    },
    HostSpec {
        game: GameKind::Hexen2,
        pack: None,
        listen: None,
        setup: course_setup!(jump!(), "WriteByte(2, 30); WriteByte(2, 1);"),
    },
];

/// The far end of its high floor past the lift.
const FAR: [f32; 3] = [1216.0, 0.0, 152.0];

/// How near a listed foe comes to end a walk again (`AGPLAY_KNOWN_FOE_NEAR`, AGPLAY-4.10).
const KNOWN_FOE_NEAR: f64 = 256.0;

/// The bottom of the pit, from which no route leads out.
const PIT: [f32; 3] = [48.0, 0.0, -168.0];

/// The `waterlevel` at which the player swims rather than walks, `waterlevel >= 2` in
/// `SV_ClientThink` and `PlayerMove` (PHYS-9.1, QW-10.1, H2-17.1).
const SWIMMING: f32 = 2.0;

pub(super) fn surface(texture: &str) -> Surface {
    Surface {
        texture: texture.as_bytes().to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    }
}

pub(super) fn cuboid(min: [f64; 3], max: [f64; 3]) -> Brush {
    Brush::cuboid(
        DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
        &surface("rock"),
    )
    .unwrap()
}

pub(super) fn entity(classname: &str, pairs: &[(&str, &str)], brushes: Vec<Brush>) -> Entity {
    let mut entity = Entity::new();
    entity.set(b"classname", classname.as_bytes()).unwrap();
    for (key, value) in pairs {
        entity.set(key.as_bytes(), value.as_bytes()).unwrap();
    }
    entity.items.extend(brushes.into_iter().map(Item::Brush));
    entity
}

/// A sealed course from x -512 to 1280 along a corridor 256 wide: the start's floor, a pit 96
/// across to jump, a floor, a pool 256 long to swim with steps up out of its far end, a floor,
/// a lift (`func_plat`) that rises 128, and the high floor at the far end.
pub(super) fn course() -> MapFile {
    let (west, east, wide, high, wall) = (-512.0, 1280.0, 128.0, 384.0, 16.0);
    let bottom = -320.0;
    let floor = |from: f64, to: f64, top: f64| cuboid([from, -wide, bottom], [to, wide, top]);
    let mut brushes = vec![
        // The shell.
        cuboid(
            [west - wall, -wide - wall, bottom - wall],
            [east + wall, wide + wall, bottom],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid(
            [west - wall, -wide - wall, bottom],
            [west, wide + wall, high],
        ),
        cuboid(
            [east, -wide - wall, bottom],
            [east + wall, wide + wall, high],
        ),
        cuboid([west, -wide - wall, bottom], [east, -wide, high]),
        cuboid([west, wide, bottom], [east, wide + wall, high]),
        // The start's floor, the pit's bottom, the floor past it, the pool's bottom, the floor
        // past the pool, the lift's shaft and the high floor.
        floor(west, 0.0, 0.0),
        floor(0.0, 96.0, -192.0),
        floor(96.0, 352.0, 0.0),
        floor(352.0, 736.0, -128.0),
        floor(736.0, 864.0, 0.0),
        floor(864.0, 992.0, -16.0),
        floor(992.0, east, 128.0),
    ];
    // Steps up out of the pool's far end, each 16 higher and 16 deep, under the water.
    for step in 1..8_u8 {
        let from = 608.0 + 16.0 * f64::from(step - 1);
        brushes.push(floor(from, from + 16.0, -128.0 + 16.0 * f64::from(step)));
    }
    let water = Brush::cuboid(
        DBounds::new(
            DVec3::new(352.0, -wide, -128.0),
            DVec3::new(736.0, wide, -8.0),
        ),
        &surface("*water"),
    )
    .unwrap();
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity("func_group", &[], vec![water]));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "func_plat",
        &[("height", "128")],
        vec![cuboid([864.0, -wide, 120.0], [992.0, wide, 128.0])],
    ));
    file
}

/// `map` compiled for `game`.
pub(super) fn compiled(game: GameKind, map: &MapFile) -> Vec<u8> {
    qs_map_bsp::Compiler::default()
        .for_game(BspFormat::from(game))
        .compile(&map.to_bytes(), None)
        .unwrap()
        .bsp
}

/// A sealed run from x -512 to 1024 along a corridor 256 wide: the start's floor, then three pits
/// 96 across with a floor 128 long between each and the next, so the player jumps again as soon
/// as it lands, and the far floor.
fn leaps() -> MapFile {
    let (west, east, wide, high, wall) = (-512.0, 1024.0, 128.0, 256.0, 16.0);
    let bottom = -256.0;
    let floor = |from: f64, to: f64, top: f64| cuboid([from, -wide, bottom], [to, wide, top]);
    let mut brushes = vec![
        cuboid(
            [west - wall, -wide - wall, bottom - wall],
            [east + wall, wide + wall, bottom],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid(
            [west - wall, -wide - wall, bottom],
            [west, wide + wall, high],
        ),
        cuboid(
            [east, -wide - wall, bottom],
            [east + wall, wide + wall, high],
        ),
        cuboid([west, -wide - wall, bottom], [east, -wide, high]),
        cuboid([west, wide, bottom], [east, wide + wall, high]),
        floor(west, 0.0, 0.0),
    ];
    for pit in 0..3_u8 {
        let from = 224.0 * f64::from(pit);
        brushes.push(floor(from, from + 96.0, -192.0));
        let next = if pit == 2 { east } else { from + 224.0 };
        brushes.push(floor(from + 96.0, next, 0.0));
    }
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file
}

/// A corridor 256 wide with a floor from x -512 to 0, a pool of slime 256 across and a floor from
/// there to 1024, and `over`, what there is to cross the pool by.
fn pool(over: Vec<Entity>) -> MapFile {
    let (west, east, wide, high, wall) = (-512.0, 1024.0, 128.0, 256.0, 16.0);
    let bottom = -256.0;
    let floor = |from: f64, to: f64, top: f64| cuboid([from, -wide, bottom], [to, wide, top]);
    let brushes = vec![
        cuboid(
            [west - wall, -wide - wall, bottom - wall],
            [east + wall, wide + wall, bottom],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid(
            [west - wall, -wide - wall, bottom],
            [west, wide + wall, high],
        ),
        cuboid(
            [east, -wide - wall, bottom],
            [east + wall, wide + wall, high],
        ),
        cuboid([west, -wide - wall, bottom], [east, -wide, high]),
        cuboid([west, wide, bottom], [east, wide + wall, high]),
        floor(west, 0.0, 0.0),
        floor(256.0, east, 0.0),
    ];
    let slime = Brush::cuboid(
        DBounds::new(
            DVec3::new(0.0, -wide, bottom),
            DVec3::new(256.0, wide, -96.0),
        ),
        &surface("*slime"),
    )
    .unwrap();
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity("func_group", &[], vec![slime]));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    for entity in over {
        file.push_entity(entity);
    }
    file
}

/// Two rooms with no way between them: the start's, from x -512 to 0, and one past a wall 16
/// thick, from x 16 to 512, each 256 wide and 256 high.
fn halves() -> MapFile {
    halved(Vec::new())
}

/// The two rooms of [`halves`] with `more` in them.
fn halved(more: Vec<Entity>) -> MapFile {
    let (west, east, wide, high, wall) = (-512.0, 512.0, 128.0, 256.0, 16.0);
    let brushes = vec![
        cuboid(
            [west - wall, -wide - wall, -wall],
            [east + wall, wide + wall, 0.0],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid([west - wall, -wide - wall, 0.0], [west, wide + wall, high]),
        cuboid([east, -wide - wall, 0.0], [east + wall, wide + wall, high]),
        cuboid([west, -wide - wall, 0.0], [east, -wide, high]),
        cuboid([west, wide, 0.0], [east, wide + wall, high]),
        cuboid([0.0, -wide, 0.0], [wall, wide, high]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    for entity in more {
        file.push_entity(entity);
    }
    file
}

/// A room cut across by a chasm 216 wide, as wide as the graph leaps from a place at its edge
/// to one past it (`playable::LEAP`), with the player's start in the west half.
pub(super) fn chasm() -> MapFile {
    chasm_from(-512.0, [0.0, 216.0])
}

/// [`chasm`]'s room with its chasm from x `near` to `far`, the floor west of it reaching back to x
/// `back`, with a pit behind it.
fn chasm_from(back: f64, [near, far]: [f64; 2]) -> MapFile {
    let (west, east, wide, high, wall, bottom) = (-512.0, 512.0, 256.0, 256.0, 16.0, -256.0);
    let floor = |from: f64, to: f64, top: f64| cuboid([from, -wide, bottom], [to, wide, top]);
    let brushes = vec![
        cuboid(
            [west - wall, -wide - wall, bottom - wall],
            [east + wall, wide + wall, bottom],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid(
            [west - wall, -wide - wall, bottom],
            [west, wide + wall, high],
        ),
        cuboid(
            [east, -wide - wall, bottom],
            [east + wall, wide + wall, high],
        ),
        cuboid([west, -wide - wall, bottom], [east, -wide, high]),
        cuboid([west, wide, bottom], [east, wide + wall, high]),
        floor(back, near, 0.0),
        floor(far, east, 0.0),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file
}

/// A room with the player's start on its west floor and a pool past it, up to x 0, whose water
/// stands 8 below the bank there. The bank is 32 wide, with a pit `gap` across behind it and then a
/// ledge `height` high.
fn banked(gap: f64, height: f64) -> MapFile {
    let (wide, bottom, bed) = (256.0, -256.0, -96.0);
    let mut file = chasm_from(-512.0, [-256.0, 496.0]);
    for brush in [
        cuboid([-256.0, -wide, bottom], [0.0, wide, bed]),
        cuboid([0.0, -wide, bottom], [32.0, wide, 0.0]),
        cuboid([32.0 + gap, -wide, bottom], [512.0, wide, height]),
    ] {
        file.entities[0].items.push(Item::Brush(brush));
    }
    // Steps up out of the pool, each 16 higher and 16 deep, under the water.
    for step in 1..6_u8 {
        let (from, up) = (16.0 * f64::from(step) - 96.0, 16.0 * f64::from(step));
        let step = cuboid([from, -wide, bottom], [from + 16.0, wide, bed + up]);
        file.entities[0].items.push(Item::Brush(step));
    }
    let water = Brush::cuboid(
        DBounds::new(DVec3::new(-256.0, -wide, bed), DVec3::new(0.0, wide, -8.0)),
        &surface("*water"),
    );
    file.push_entity(entity("func_group", &[], vec![water.unwrap()]));
    file
}

/// A room with the player's start on its west floor, up to x 0, and a strip 40 wide and 24 lower
/// along it past a pit 96 across, with a pit behind the strip to the east wall.
fn stripped() -> MapFile {
    let mut file = chasm_from(-512.0, [0.0, 500.0]);
    let strip = cuboid([96.0, -256.0, -256.0], [136.0, 256.0, -24.0]);
    file.entities[0].items.push(Item::Brush(strip));
    file
}

/// A room with a ledge `height` high across its east half, from x 0, and the player's start in
/// its west half.
fn ledged(height: f64) -> MapFile {
    let (west, east, wide, high, wall) = (-512.0, 512.0, 128.0, 256.0, 16.0);
    let brushes = vec![
        cuboid(
            [west - wall, -wide - wall, -wall],
            [east + wall, wide + wall, 0.0],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid([west - wall, -wide - wall, 0.0], [west, wide + wall, high]),
        cuboid([east, -wide - wall, 0.0], [east + wall, wide + wall, high]),
        cuboid([west, -wide - wall, 0.0], [east, -wide, high]),
        cuboid([west, wide, 0.0], [east, wide + wall, high]),
        cuboid([0.0, -wide, 0.0], [east, wide, height]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file
}

/// A room cut across by a pit from x -`half` to `half`, with a beam 48 wide along its middle,
/// y -24 to 24, across it: wider than any leap at 192, the beam the only way over; narrower,
/// leapt from the beam's side to the far floor.
fn beamed(half: f64) -> MapFile {
    let (west, east, wide, high, wall, bottom) = (-512.0, 512.0, 256.0, 256.0, 16.0, -256.0);
    let brushes = vec![
        cuboid(
            [west - wall, -wide - wall, bottom - wall],
            [east + wall, wide + wall, bottom],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid(
            [west - wall, -wide - wall, bottom],
            [west, wide + wall, high],
        ),
        cuboid(
            [east, -wide - wall, bottom],
            [east + wall, wide + wall, high],
        ),
        cuboid([west, -wide - wall, bottom], [east, -wide, high]),
        cuboid([west, wide, bottom], [east, wide + wall, high]),
        cuboid([west, -wide, bottom], [-half, wide, 0.0]),
        cuboid([half, -wide, bottom], [east, wide, 0.0]),
        cuboid([-half, -24.0, bottom], [half, 24.0, 0.0]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file
}

/// How far a ramp of [`ramped`] rises along x for each unit across.
const RAMP_SLOPE: f32 = 0.5;
/// Where the ramp of [`ramped`] ends, at x, and its top and the plateau past it begin.
const RAMP_END: f32 = 384.0;

/// A room with a ramp 128 wide, y -64 to 64, rising [`RAMP_SLOPE`] a unit from the floor at x 0
/// to a plateau 192 high from x 384 to the east wall, and the player's start west of it: each
/// pace up the ramp climbs less than a step, and a place 40 ahead more than one.
fn ramped() -> MapFile {
    let (west, east, wide, high, wall) = (-512.0, 640.0, 256.0, 320.0, 16.0);
    let top = f64::from(RAMP_END * RAMP_SLOPE);
    let block = cuboid([0.0, -64.0, 0.0], [f64::from(RAMP_END), 64.0, top]);
    let slant = plane([
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(f64::from(RAMP_END), 0.0, top),
        DVec3::new(0.0, 64.0, 0.0),
    ])
    .unwrap();
    let (one, other) = block.split(slant, &surface("rock")).unwrap();
    // The part under the slant: none of its corners over the ramp's foot is above the floor.
    let ramp = [one, other]
        .into_iter()
        .flatten()
        .find(|part| !part.vertices().iter().any(|v| v.x() < 1.0 && v.z() > 1.0))
        .unwrap();
    let brushes = vec![
        cuboid(
            [west - wall, -wide - wall, -wall],
            [east + wall, wide + wall, 0.0],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid([west - wall, -wide - wall, 0.0], [west, wide + wall, high]),
        cuboid([east, -wide - wall, 0.0], [east + wall, wide + wall, high]),
        cuboid([west, -wide - wall, 0.0], [east, -wide, high]),
        cuboid([west, wide, 0.0], [east, wide + wall, high]),
        ramp,
        cuboid([f64::from(RAMP_END), -64.0, 0.0], [east, 64.0, top]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file
}

/// A settled host of `spec` with the course in place of the floor, the player at its start.
fn on_course(spec: HostSpec) -> Host {
    on_map(spec, "course", &course())
}

/// A settled host of `spec` with `map` compiled as `name` in place of the floor, the player at
/// its start.
pub(super) fn on_map(spec: HostSpec, name: &str, map: &MapFile) -> Host {
    let mut host = settled_as(spec);
    let base = match spec.game {
        GameKind::Hexen2 => "data1",
        GameKind::Quake | GameKind::QuakeWorld => "id1",
    };
    std::fs::write(
        host._install.0.join(format!("{base}/maps/{name}.bsp")),
        compiled(spec.game, map),
    )
    .unwrap();
    // QuakeWorld's server plays deathmatch unless told otherwise (`deathmatch` is 1 in
    // `sv_main.c`), where a monster is no foe (AGPLAY-4.10).
    host.call("console", &json!({ "command": "deathmatch 0" }));
    host.call("console", &json!({ "command": format!("map {name}") }));
    super::advanced_state(&mut host, 72);
    host
}

/// `goto` with `params` in `host`, the graph waited for: its answer, checked against its
/// schema, and the player's origin and `waterlevel` after each frame.
fn walked(host: &mut Host, params: &Value) -> (Value, Vec<([f32; 3], f32)>) {
    walked_with(host, params, |_| {})
}

/// [`walked`], with `each` run on `host` after each frame the walk has not ended on.
fn walked_with(
    host: &mut Host,
    params: &Value,
    mut each: impl FnMut(&mut Host),
) -> (Value, Vec<([f32; 3], f32)>) {
    let id = Id::Number(7000);
    let asked = host.world.game.call(&id, "goto", params);
    assert!(matches!(asked, Answer::Later), "{params}");
    // AGPLAY-1.11: the walk's answer is pending from when it is asked until it is answered.
    assert!(host.world.game.answer_pending(), "{params}");
    let mut origins = Vec::new();
    while origins.len() < 2000 {
        // The first, and the one made again from where the player is (AGPLAY-4.22).
        host.world.game.wait_for_bot_graph();
        host.frame();
        origins.push((host.origin(), host.float("waterlevel")));
        let responses = host.world.game.take_responses();
        if let Some((_, outcome)) = responses.into_iter().find(|(answered, _)| *answered == id) {
            let ended = outcome.unwrap();
            check_schema("goto.result", &ended).unwrap();
            assert!(!host.world.game.answer_pending(), "{ended}");
            return (ended, origins);
        }
        each(host);
    }
    panic!("goto was never answered");
}

/// An entity of `classname` spawned at `origin` in `host`, and its edict.
pub(super) fn spawned(host: &mut Host, classname: &str, origin: [f32; 3]) -> u64 {
    let [x, y, z] = origin;
    let keyvalues = json!([{ "key": "origin", "value": format!("{x} {y} {z}") }]);
    let params = json!({ "classname": classname, "keyvalues": keyvalues });
    let (result, _) = host.call("entity/spawn", &params);
    result["edict"].as_u64().unwrap()
}

/// Frames enough for a spawned edict to reach the client, which QuakeWorld's server sends
/// fewer packets than the host runs frames.
pub(super) const SENDS: u32 = 10;

/// Edict `edict` listed by a digest of `host` once the client has been sent it and the graph
/// a view is made of waited for, so a walk may go to it (AGPLAY-4.13).
fn listed(host: &mut Host, edict: u64) {
    let (ended, _) = host.call("advance", &json!({ "frames": SENDS }));
    assert_eq!(ended["end"], "done", "{ended}");
    let state = super::view::state(host, Some(4096.0));
    let entities = state["entities"].as_array().unwrap();
    assert!(
        entities.iter().any(|entity| entity["edict"] == edict),
        "edict {edict} is not in sight: {state}"
    );
}

/// The distance from `a` to `b`.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt()
}

// spec AGPLAY-1.11: the walk's answer is pending from when it is asked until it is answered
// spec AGPLAY-4.7: no move reaches the game with jump held while FL_JUMPRELEASED is clear
// spec AGPLAY-4.31, AGPLAY-4.16, AGPLAY-4.18: the player walks the bots' route to a far point
// across a gap it jumps, a pool it swims and a lift it waits on and rides, holding its own
// buttons, and the walk is answered `arrived` with the frames, the time and the digest, the
// game paused, in Quake, QuakeWorld and Hexen II
#[test]
fn the_player_walks_to_a_far_point_across_a_jump_water_and_a_lift() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let (ended, origins) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let frames = ended["frames"].as_u64().unwrap();
        assert!(
            (frames..=frames + 1).contains(&(origins.len() as u64)),
            "{game:?}: {frames} frames ran in {} host frames",
            origins.len()
        );
        assert!(ended["time"].is_number() && ended["state"]["player"] == "alive");
        let deepest = origins.iter().map(|o| o.1).fold(0.0, f32::max);
        assert!(deepest >= SWIMMING, "{game:?}: it never swam: {deepest}");
        let [x, _, z] = host.origin();
        assert!(x > 1100.0 && z > 150.0, "{game:?}: {:?}", host.origin());
        assert!(host.world.game.paused(), "{game:?}");
        assert!(
            origins
                .iter()
                .all(|(o, _)| o[0] < 0.0 || o[0] > 96.0 || o[2] > -64.0),
            "{game:?}: it fell into the pit"
        );
        assert_eq!(
            host.float("pogo"),
            0.0,
            "{game:?}: jump held while not let go"
        );
    }
}

/// The level of the 2026-12-18 play test that found L-246: random_small_2000, the generator's
/// small level of seed 2000 with id's textures, and the bounds of its lift's plat as drawn, at its
/// top. The level is moved so that its `info_player_start` is where the courses' QuakeC puts the
/// player, `-448 0 24`.
fn random_small_2000() -> (MapFile, [f64; 3], [f64; 3]) {
    use qs_map_gen::{Classes, Request, Roster, Size};
    let textures: Vec<String> = [
        "tech04_1",
        "tech06_1",
        "sfloor4_1",
        "tech01_1",
        "tech03_1",
        "adoor01_2",
        "wbrick1_5",
        "city4_7",
        "wizwood1_8",
        "wizmet1_2",
        "door02_2",
        "metal4_4",
        "metal5_2",
        "metal2_2",
        "rune1_1",
        "door01_2",
        "*lava1",
        "*slime0",
        "*water1",
        "sky1",
        "sky4",
        "trigger",
    ]
    .map(str::to_owned)
    .to_vec();
    let level = Request {
        seed: 2000,
        size: Size::Small,
        textures: &textures,
        classes: &Classes::Any,
        name: "random",
        roster: Roster::Quake,
    }
    .generate()
    .unwrap();
    let mut map = level.map;
    let origin = |entity: &Entity| -> Option<[f64; 3]> {
        let text = std::str::from_utf8(entity.value(b"origin")?).ok()?;
        let mut parts = text.split_whitespace().map(|part| part.parse::<f64>().ok());
        Some([parts.next()??, parts.next()??, parts.next()??])
    };
    let start = map
        .entities
        .iter()
        .find(|entity| entity.classname() == Some(b"info_player_start".as_slice()))
        .and_then(origin)
        .unwrap();
    let by = DVec3::new(-448.0 - start[0], -start[1], 24.0 - start[2]);
    for entity in &mut map.entities {
        if let Some([x, y, z]) = origin(entity) {
            let moved = format!("{} {} {}", x + by.x(), y + by.y(), z + by.z());
            entity.set(b"origin", moved.as_bytes()).unwrap();
        }
        for item in &mut entity.items {
            if let Item::Brush(brush) = item {
                *brush = brush.translated(by, TextureLock::Locked).unwrap();
            }
        }
    }
    let plat = map
        .entities
        .iter()
        .find(|entity| entity.classname() == Some(b"func_plat".as_slice()))
        .unwrap();
    let corners: Vec<DVec3> = plat.brushes().flat_map(Brush::vertices).collect();
    let around = DBounds::around(&corners).unwrap();
    (map, around.mins().get(), around.maxs().get())
}

// spec BOT-4.10, BOT-4.11: on the level of the 2026-12-18 play test (L-246), with its monsters
// gone: once the player has ridden the lift up and stands on its top landing, and the plat has gone
// back down, a walk to the lower floor past the lift arrives within one walk, in Quake
#[test]
fn a_walk_goes_down_a_lift_from_its_top_landing() {
    /// How far the lift goes down: its `height`.
    const HEIGHT: f64 = 128.0;
    /// How many walks of a walk's frames the first may take, from the level's start, far off.
    const FIRST_WALKS: usize = 4;
    /// Frames to wait on the landing for the plat to go back down: 3 seconds at its top
    /// (`plat_hit_top`), and its way down.
    const PLAT_BACK: u32 = 600;
    let (mut map, lo, hi) = random_small_2000();
    map.entities.retain(|entity| {
        !entity
            .classname()
            .is_some_and(|name| name.starts_with(b"monster_"))
    });
    // The courses' QuakeC gives a plat id's trigger field (`plat_center_touch`) with
    // `spawnflags` 128, as the play test's game, id 1.01, gives every plat.
    for entity in &mut map.entities {
        if entity.classname() == Some(b"func_plat".as_slice()) {
            entity.set(b"spawnflags", b"128").unwrap();
        }
    }
    // The lift runs along x, its top landing to the west and its lower floor to the east.
    assert!(hi[0] - lo[0] > hi[1] - lo[1], "{lo:?} {hi:?}");
    let middle = (lo[1] + hi[1]) / 2.0;
    let standing = |x: f64, top: f64| json!({ "point": [x, middle, top + 24.0] });
    let mut host = on_map(COURSES[0], "random", &map);
    // Onto the plat at its bottom, which carries the player up.
    let on_plat = standing((lo[0] + hi[0]) / 2.0, hi[2] - HEIGHT);
    let (mut ended, _) = walked(&mut host, &on_plat);
    for _ in 1..FIRST_WALKS {
        if ended["end"] != "done" {
            break;
        }
        (ended, _) = walked(&mut host, &on_plat);
    }
    assert_eq!(ended["end"], "arrived", "onto the plat: {ended}");
    let (ended, _) = walked(&mut host, &standing(lo[0] - 32.0, hi[2]));
    assert_eq!(ended["end"], "arrived", "to the landing: {ended}");
    super::advanced_state(&mut host, PLAT_BACK);
    let (ended, _) = walked(&mut host, &standing(hi[0] + 124.0, hi[2] - HEIGHT));
    assert_eq!(ended["end"], "arrived", "down the lift: {ended}");
}

/// A sealed corridor 112 wide with a lift as long as the generator makes one, with id's trigger
/// field: from the landing the player starts on, whose floor is at 0, x 0 to 224 down 128 to a
/// floor to the east, whose way in is 112 high.
fn long_lift() -> MapFile {
    let (west, east, wide, high, low, wall) = (-512.0, 736.0, 56.0, 256.0, -128.0, 16.0);
    let block = |from: f64, to: f64, [bottom, top]: [f64; 2]| {
        cuboid([from, -wide, bottom], [to, wide, top])
    };
    let under = low - 2.0 * wall;
    let (south, north) = (-wide - wall, wide + wall);
    let brushes = vec![
        cuboid(
            [west - wall, south, under - wall],
            [east + wall, north, under],
        ),
        cuboid(
            [west - wall, south, high],
            [east + wall, north, high + wall],
        ),
        cuboid([west - wall, south, under], [west, north, high]),
        cuboid([east, south, under], [east + wall, north, high]),
        cuboid([west, south, under], [east, -wide, high]),
        cuboid([west, wide, under], [east, north, high]),
        block(west, 0.0, [under, 0.0]),
        block(0.0, 224.0, [under, low - wall]),
        block(224.0, east, [under, low]),
        block(224.0, 240.0, [-wall, high]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "func_plat",
        &[("height", "128"), ("spawnflags", "128")],
        vec![block(0.0, 224.0, [-wall, 0.0])],
    ));
    file
}

// spec BOT-4.23: down a lift 224 long that takes a second to go down, a walk arrives within one
// walk, though the plat is at its bottom when it starts and the way off is at the far end: to the
// floor past the lift, from its landing and from the raised lift, and to the lift's own bottom, in
// each game. Before, the walker waited a run's slide away, leapt over the plat going down and was
// carried up again (Hexen II, seed 1798012236)
#[test]
fn a_walk_goes_down_a_long_lift_in_one_go() {
    let (floor, bottom, on_lift) = ([400.0, 0.0], [150.0, 0.0], [100.0, 0.0]);
    for spec in COURSES {
        let game = spec.game;
        for (from, to) in [
            (None, floor),
            (Some(on_lift), floor),
            (Some(on_lift), bottom),
        ] {
            let mut host = on_map(spec, "longlift", &long_lift());
            if let Some([x, y]) = from {
                let (ended, _) = walked(&mut host, &json!({ "point": [x, y, -104.0] }));
                assert_eq!(ended["end"], "arrived", "{game:?}, onto the lift: {ended}");
                // The lift carries the player up, and waits at its top while it stands there.
                super::advanced_state(&mut host, 300);
                assert!(host.origin()[2] > -30.0, "{game:?}: {:?}", host.origin());
            }
            let [x, y] = to;
            let (ended, _) = walked(&mut host, &json!({ "point": [x, y, -104.0] }));
            assert_eq!(
                ended["end"], "arrived",
                "{game:?}, {from:?} to {to:?}: {ended}"
            );
        }
    }
}

// spec AGPLAY-4.7: the player jumps three pits in a row, each with a jump of its own as soon as it
// lands, and no move reaches the game with jump held while FL_JUMPRELEASED is clear, though in
// QuakeWorld the client sends fewer moves than the host runs frames, in Quake and QuakeWorld
#[test]
fn the_player_jumps_pit_after_pit() {
    // Hexen II's jump carries the player past the end of a floor 128 long.
    for spec in COURSES
        .into_iter()
        .filter(|spec| spec.game != GameKind::Hexen2)
    {
        let game = spec.game;
        let mut host = on_map(spec, "leaps", &leaps());
        let (ended, origins) = walked(&mut host, &json!({ "point": [960.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert!(
            origins.iter().all(|(o, _)| o[2] > -64.0),
            "{game:?}: it fell into a pit"
        );
        assert_eq!(
            host.float("pogo"),
            0.0,
            "{game:?}: jump held while not let go"
        );
    }
}

// spec AGPLAY-4.17, AGPLAY-4.31, AGPLAY-4.10: an edict is walked toward where a player stands on
// it until the player touches it, and a second walk takes the graph the first made without
// waiting, in each game
#[test]
fn the_player_walks_to_an_edict() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let item = spawned(&mut host, "item_thing", [1216.0, 64.0, 129.0]);
        listed(&mut host, item);
        let (ended, _) = walked(&mut host, &json!({ "edict": item }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let place = [1216.0, 64.0, 129.0 + 1.0 + 24.0];
        assert!(
            distance(host.origin(), place) < TOUCHING,
            "{game:?}: {:?}",
            host.origin()
        );
        let (back, _) = host.call("goto", &json!({ "point": [800.0, 0.0, 24.0] }));
        assert_eq!(back["end"], "arrived", "{game:?}: {back}");
    }
}

// spec AGPLAY-4.10: a walk to a button, an edict that stops the player, ends once the player's move
// has run its touch, from wherever it starts and from against it, in each game
#[test]
fn a_walk_to_a_button_presses_it() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let button = spawned(&mut host, "button", [-200.0, 0.0, 1.0]);
        listed(&mut host, button);
        for from in [-300.0, -301.0, -302.0, -303.0, -304.0] {
            walked(&mut host, &json!({ "point": [from, 0.0, 24.0] }));
            for start in ["away", "against it"] {
                let before = host.float("pressed");
                let (ended, _) = walked(&mut host, &json!({ "edict": button }));
                assert_eq!(ended["end"], "arrived", "{game:?} {from} {start}: {ended}");
                let pressed = host.float("pressed") > before;
                assert!(pressed, "{game:?} {from} {start}: {:?}", host.origin());
            }
        }
    }
}

// spec AGPLAY-4.10: a walk to an edict over a pit stops at the pit's edge, in each game
#[test]
fn a_walk_to_a_button_over_a_pit_stops_at_the_edge() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let over = spawned(&mut host, "button", [48.0, 0.0, 1.0]);
        listed(&mut host, over);
        let (ended, origins) = walked(&mut host, &json!({ "edict": over }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let [x, _, z] = host.origin();
        assert!(x < 16.0 && z > -8.0, "{game:?}: {:?}", host.origin());
        assert!(origins.len() < 720, "{game:?}: {} frames", origins.len());
    }
}

// spec BOT-2.7, AGPLAY-4.31: a walk over a bridge that has not been brought in has no route, and
// arrives once it is in, in each game
// spec AGPLAY-5.2: the places on it are in the view only once it is in
#[test]
fn a_walk_waits_for_a_bridge_to_be_in() {
    let bridge = || {
        let deck = cuboid([0.0, -64.0, -16.0], [256.0, 64.0, 0.0]);
        let button = cuboid([-500.0, 120.0, 0.0], [-480.0, 128.0, 40.0]);
        vec![
            entity(
                "func_door",
                &[
                    ("targetname", "bridge"),
                    ("spawnflags", "1"),
                    ("angle", "-2"),
                    ("lip", "-48"),
                    ("wait", "-1"),
                ],
                vec![deck],
            ),
            entity("func_button", &[("target", "bridge")], vec![button]),
        ]
    };
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "pool", &pool(bridge()));
        let over = json!({ "point": [384.0, 0.0, 24.0] });
        let (ended, _) = walked(&mut host, &over);
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
        let on_bridge = |host: &mut Host| {
            let (state, _) = host.call("state", &json!({ "radius": 2048 }));
            let places = state["view"]["places"].as_array().unwrap().clone();
            places
                .iter()
                .filter_map(|place| {
                    Some((place["point"][0].as_f64()?, place["point"][2].as_f64()?))
                })
                .filter(|(x, z)| (16.0..240.0).contains(x) && *z > 0.0)
                .count()
        };
        assert_eq!(on_bridge(&mut host), 0, "{game:?}: away");
        spawned(&mut host, "bridge_in", [0.0; 3]);
        assert_ne!(on_bridge(&mut host), 0, "{game:?}: in");
        let (ended, _) = walked(&mut host, &over);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert!(host.origin()[0] > 340.0, "{game:?}: {:?}", host.origin());
    }
}

// spec BOT-2.7, BOT-2.18: a walk crosses a pit too wide to leap over a button in it, which sinks as
// it is stood on; it goes back over one that has come back up by itself, and has no route over one
// that stays down, out of a jump's reach, in each game
#[test]
fn a_walk_crosses_a_pit_over_a_button() {
    for spec in COURSES {
        let game = spec.game;
        for (wait, back) in [("1", "arrived"), ("-1", "no_route")] {
            let mut map = chasm_from(-512.0, [-128.0, 272.0]);
            let block = cuboid([40.0, -32.0, -100.0], [104.0, 32.0, 0.0]);
            let pairs = [("angle", "-2"), ("wait", wait)];
            map.push_entity(entity("func_button", &pairs, vec![block]));
            let mut host = on_map(spec, "button", &map);
            for (x, frames, end) in [(400.0, 504, "arrived"), (-448.0, 0, back)] {
                let (ended, origins) = walked(&mut host, &json!({ "point": [x, 0.0, 24.0] }));
                assert_eq!(ended["end"], end, "{game:?}, wait {wait}, to {x}: {ended}");
                let lowest = origins
                    .iter()
                    .map(|(origin, _)| origin[2])
                    .fold(f32::INFINITY, f32::min);
                assert!(lowest > -60.0, "{game:?}, wait {wait}: it fell to {lowest}");
                if frames > 0 {
                    host.call("advance", &json!({ "frames": frames }));
                }
            }
        }
    }
}

// spec AGPLAY-4.31, BOT-2.7: with a ledge round the pit a walk goes over by it while the bridge is
// away, and over the bridge once it is in, in each game
#[test]
fn a_walk_goes_round_a_bridge_that_is_away() {
    let deck = cuboid([0.0, -128.0, -16.0], [256.0, -32.0, 0.0]);
    let door = [
        ("targetname", "bridge"),
        ("spawnflags", "1"),
        ("angle", "-2"),
        ("lip", "-48"),
        ("wait", "-1"),
    ];
    let button = cuboid([-500.0, 120.0, 0.0], [-480.0, 128.0, 40.0]);
    let ledge = cuboid([0.0, 64.0, -16.0], [256.0, 128.0, 0.0]);
    let over = vec![
        entity("func_group", &[], vec![ledge]),
        entity("func_door", &door, vec![deck]),
        entity("func_button", &[("target", "bridge")], vec![button]),
    ];
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "round", &pool(over.clone()));
        for (to, ledge) in [([320.0, -96.0, 24.0], true), ([-64.0, -96.0, 24.0], false)] {
            let (ended, track) = walked(&mut host, &json!({ "point": to }));
            assert_eq!(ended["end"], "arrived", "{game:?}, {to:?}: {ended}");
            // Over the middle of the pit.
            let over = track.iter().find(|(at, _)| (at[0] - 128.0).abs() < 24.0);
            let ([_, y, z], _) = over.unwrap();
            assert_eq!(*y > 48.0, ledge, "{game:?}, {to:?}: {y}");
            assert!(*z > 0.0, "{game:?}, {to:?}: {z}");
            spawned(&mut host, "bridge_in", [0.0; 3]);
        }
    }
}

// spec AGPLAY-4.25, BOT-2.22: a walkway two thirds of the way over a pool of slime leaves a gap
// leapt to the far floor; a dry walk there has no route and stays on the walkway's side, and a
// walk through leaps it, in each game
#[test]
fn a_dry_walk_makes_no_leap_over_slime() {
    let walkway = cuboid([0.0, -32.0, -16.0], [160.0, 32.0, 0.0]);
    let map = pool(vec![entity("func_group", &[], vec![walkway])]);
    let over = [384.0, 0.0, 24.0];
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "walkway", &map);
        let dry = json!({ "point": over, "wading": "dry" });
        let (ended, _) = walked(&mut host, &dry);
        assert_eq!(ended["end"], "no_route", "{game:?}, dry: {ended}");
        assert!(host.origin()[0] < 0.0, "{game:?}: {:?}", host.origin());
        let (ended, track) = walked(&mut host, &json!({ "point": over }));
        assert_eq!(ended["end"], "arrived", "{game:?}, through: {ended}");
        let lowest = track
            .iter()
            .map(|(origin, _)| origin[2])
            .fold(f32::INFINITY, f32::min);
        assert!(lowest > -60.0, "{game:?}: it fell to {lowest}");
    }
}

// spec BOT-2.7, AGPLAY-4.31: a train's deck is walked onto at the stop it is at, and off it only at
// the stop it has come to: between two there is no route off it, in each game
#[test]
fn a_walk_leaves_a_train_only_at_its_stop() {
    let train = || {
        let deck = cuboid([-32.0, -64.0, -8.0], [32.0, 64.0, 8.0]);
        let corner = |name: &str, next: &str, origin: &str| {
            entity(
                "path_corner",
                &[("targetname", name), ("target", next), ("origin", origin)],
                Vec::new(),
            )
        };
        vec![
            entity("func_train", &[("target", "near")], vec![deck]),
            corner("near", "far", "-32 -64 -8"),
            corner("far", "near", "224 -64 -8"),
        ]
    };
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "pool", &pool(train()));
        let over = json!({ "point": [384.0, 0.0, 24.0] });
        let (ended, _) = walked(&mut host, &over);
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
        let deck = json!({ "point": [-8.0, 0.0, 32.0] });
        let (ended, _) = walked(&mut host, &deck);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        spawned(&mut host, "boat_on", [0.0; 3]);
        let (ended, _) = walked(&mut host, &over);
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
        spawned(&mut host, "boat_on", [0.0; 3]);
        let (ended, _) = walked(&mut host, &over);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert!(host.origin()[2] > -8.0, "{game:?}: {:?}", host.origin());
    }
}

// spec AGPLAY-4.31, AGPLAY-4.10: an edict whose middle is farther than AGPLAY_PLACE_REACH from
// any place, a slab across the corridor, is walked to until the player touches its box
#[test]
fn the_player_walks_to_a_wide_edict() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let slab = spawned(&mut host, "slab", [-200.0, 0.0, 0.0]);
        listed(&mut host, slab);
        let (ended, _) = walked(&mut host, &json!({ "edict": slab }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let [x, _, _] = host.origin();
        assert!(
            (-330.0..-296.0).contains(&x),
            "{game:?}: {:?}",
            host.origin()
        );
    }
}

// spec AGPLAY-4.13: a walk to an edict no digest has listed is refused with -32602 before any
// frame, taken once a state lists it, refused again after a checkpoint from before it was listed
// is put back and after the level loads again, in each game
#[test]
fn a_walk_goes_only_to_an_edict_the_player_has_seen() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let item = spawned(&mut host, "item_thing", [160.0, 64.0, 1.0]);
        let refused = |host: &mut Host| {
            let id = Id::Number(7002);
            let asked = host.world.game.call(&id, "goto", &json!({ "edict": item }));
            let Answer::Now(Err(refused)) = asked else {
                panic!("{game:?}: a walk to an unseen edict was not refused");
            };
            assert_eq!(refused.code, ErrorCode::InvalidParams, "{game:?}");
        };
        refused(&mut host);
        host.call("checkpoint", &json!({ "name": "unseen" }));
        listed(&mut host, item);
        let (ended, _) = walked(&mut host, &json!({ "edict": item }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        host.call("restore", &json!({ "name": "unseen" }));
        refused(&mut host);
        listed(&mut host, item);
        host.call("console", &json!({ "command": "map course" }));
        super::advanced_state(&mut host, 72);
        let item = spawned(&mut host, "item_thing", [160.0, 64.0, 1.0]);
        let id = Id::Number(7003);
        let asked = host.world.game.call(&id, "goto", &json!({ "edict": item }));
        let Answer::Now(Err(refused)) = asked else {
            panic!("{game:?}: a walk to an edict listed before the load was taken");
        };
        assert_eq!(refused.code, ErrorCode::InvalidParams, "{game:?}");
    }
}

/// How far a player's origin is from where it would stand on a 32-unit item it touches: their
/// half widths, 16 each, and the unit each box is widened by, with room for a stride.
const TOUCHING: f32 = 48.0;

// spec AGPLAY-4.28: where a walk was stuck, a wall across the only corridor, every move through it
// stays out of the routes, while the way back is open and after a walk to a point before it
// arrives, so the far point has no route; a walk to an edict that arrives lets them back in, in
// each game
#[test]
fn a_move_stuck_on_stays_out_until_an_edict_is_reached() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        spawned(&mut host, "wall", [224.0, 0.0, 1.0]);
        let far = json!({ "point": FAR });
        let ends = |host: &mut Host, params: &Value| walked(host, params).0["end"].clone();
        assert_eq!(ends(&mut host, &far), "stuck", "{game:?}");
        let back = json!({ "point": [128.0, -64.0, 24.0] });
        assert_eq!(ends(&mut host, &back), "arrived", "{game:?}");
        assert_eq!(ends(&mut host, &far), "no_route", "{game:?}");
        let item = spawned(&mut host, "item_thing", [160.0, 64.0, 1.0]);
        listed(&mut host, item);
        assert_eq!(
            ends(&mut host, &json!({ "edict": item })),
            "arrived",
            "{game:?}"
        );
        assert_eq!(ends(&mut host, &far), "stuck", "{game:?}");
    }
}

// spec AGPLAY-5.2: the place a thing stands on is not listed, in each game
#[test]
fn a_place_a_thing_stands_on_is_not_listed() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let points = |host: &mut Host| -> Vec<Value> {
            let view = super::view::state(host, Some(4096.0));
            let places = view["view"]["places"].as_array().unwrap();
            places.iter().map(|place| place["point"].clone()).collect()
        };
        let point = points(&mut host).pop().unwrap();
        let at = [0, 1, 2].map(|axis| point[axis].as_f64().unwrap() as f32);
        spawned(&mut host, "slab", [at[0], at[1], at[2] - 24.0]);
        assert!(!points(&mut host).contains(&point), "{game:?}: {point}");
    }
}

// spec AGPLAY-4.28: a walk stuck jumping for a ledge, held off it by what is no edict it notes,
// notes where the player stands under its jump, so the next walk tries another way up, in each game
#[test]
fn a_walk_stuck_in_a_jump_goes_another_way_next() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "ledge", &ledged(32.0));
        spawned(&mut host, "hedge", [8.0, 0.0, 33.0]);
        let up = json!({ "point": [64.0, 0.0, 56.0] });
        let (ended, origins) = walked(&mut host, &up);
        assert_eq!(ended["end"], "stuck", "{game:?}: {ended}");
        assert!(origins.iter().all(|(at, _)| at[1].abs() < 8.0), "{game:?}");
        let (ended, origins) = walked(&mut host, &up);
        assert_eq!(ended["end"], "stuck", "{game:?}: {ended}");
        assert!(origins.iter().any(|(at, _)| at[1].abs() > 12.0), "{game:?}");
    }
}

// spec AGPLAY-4.28: a place behind what a walk was stuck on has no route while that stays, and
// once it moved away, stopped being solid or was removed a walk goes through where it was, in
// each game
#[test]
fn what_opened_after_a_walk_was_stuck_on_it_is_walked_through() {
    /// Frames past what is left of the 12 seconds the blockers stand, the walk before having
    /// taken more than two: ten seconds at 72 a second.
    const PAST_OPEN: u32 = 720;
    for spec in COURSES {
        let game = spec.game;
        for blocker in ["gate", "veil", "crate"] {
            let mut host = on_course(spec);
            spawned(&mut host, blocker, [224.0, 0.0, 1.0]);
            let far = json!({ "point": FAR });
            let end = |host: &mut Host| walked(host, &far).0["end"].clone();
            assert_eq!(end(&mut host), "stuck", "{game:?} {blocker}");
            assert_eq!(end(&mut host), "no_route", "{game:?} {blocker}");
            let (waited, _) = host.call("advance", &json!({ "frames": PAST_OPEN }));
            assert_eq!(waited["end"], "done", "{game:?} {blocker}: {waited}");
            assert_eq!(end(&mut host), "arrived", "{game:?} {blocker}");
        }
    }
}

// spec AGPLAY-4.28: a walk stuck on a crowd of monsters, no thing, notes a box with no edict; once
// the crowd has gone, a walk through where it stood arrives, though no walk to an edict has, and
// while it stands the walk goes that way again, there being no other, in each game; L-255: no walk
// answers no_route through a doorway that monsters stood in
#[test]
fn a_walk_stuck_on_monsters_goes_that_way_again() {
    /// The most frames one `advance` runs.
    const ADVANCE_MOST: u32 = 720;
    /// The advances that pass the 60 seconds the mob stands: a minute at 72 frames a second.
    const ADVANCES_PAST_GONE: u32 = 6;
    /// Walks into the mob: more than the ways past it, which are fewer than the mob's 256
    /// units across over the 16-unit boxes noted.
    const TRIES: usize = 6;
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        spawned(&mut host, "mob", [224.0, 0.0, 1.0]);
        let far = json!({ "point": FAR });
        let end = |host: &mut Host| walked(host, &far).0["end"].clone();
        // Each walk stuck notes another box, till they cover every way past the mob; then it
        // goes through them again rather than finding no route.
        for walk in 0..TRIES * 2 {
            assert_eq!(end(&mut host), "stuck", "{game:?}: walk {walk}");
        }
        for _ in 0..ADVANCES_PAST_GONE {
            let (waited, _) = host.call("advance", &json!({ "frames": ADVANCE_MOST }));
            assert_eq!(waited["end"], "done", "{game:?}: {waited}");
        }
        assert_eq!(end(&mut host), "arrived", "{game:?}");
    }
}

/// The end of a walk to the far point in a host of `spec` set up by `prepare`.
fn ended_as(spec: HostSpec, prepare: fn(&mut Host), params: &Value) -> Value {
    let mut host = on_course(spec);
    prepare(&mut host);
    walked(&mut host, params).0
}

/// An end of a walk, what sets it up and the walk's parameters.
type Ending = (&'static str, fn(&mut Host), Value);

// spec AGPLAY-4.10: a walk ends with `done` once its frames ran, `damage` when the client reads a
// svc_damage, `foe` when a monster in the pit, hidden by the start's floor, comes into sight,
// `level_change` when a level loads and `stuck` when the player moves less than 32 units in two
// seconds, in each game
#[test]
fn a_walk_ends_on_the_first_of_its_ends() {
    let far = json!({ "point": FAR });
    let cases: [Ending; 5] = [
        ("done", |_| {}, json!({ "point": FAR, "frames": 10 })),
        (
            "damage",
            |host| {
                spawned(host, "pain", [-128.0, 0.0, 24.0]);
            },
            far.clone(),
        ),
        (
            "foe",
            |host| {
                spawned(host, "monster_thing", PIT);
            },
            far.clone(),
        ),
        (
            "level_change",
            |host| {
                spawned(host, "changer", [-448.0, 0.0, 64.0]);
            },
            far.clone(),
        ),
        (
            "stuck",
            |host| {
                spawned(host, "wall", [224.0, 0.0, 1.0]);
            },
            far,
        ),
    ];
    for spec in COURSES {
        for (end, prepare, params) in &cases {
            let ended = ended_as(spec, *prepare, params);
            assert_eq!(ended["end"], *end, "{:?}: {ended}", spec.game);
        }
    }
}

// spec AGPLAY-4.14: a monster spawned in the pit as the player leaps it comes into sight in
// the air, and the walk ends `foe` once the player has landed on the far side, not over the
// pit, in each game
#[test]
fn a_walk_ends_once_the_player_lands() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let mut foe = None;
        let (ended, _) = walked_with(&mut host, &json!({ "point": FAR }), |host| {
            let [x, _, z] = host.origin();
            if foe.is_none() && x > 0.0 && z > 40.0 {
                foe = Some(spawned(host, "monster_thing", PIT));
            }
        });
        assert!(foe.is_some(), "{game:?}: the player never leapt: {ended}");
        assert_eq!(ended["end"], "foe", "{game:?}: {ended}");
        assert_eq!(ended["state"]["on_ground"], true, "{game:?}: {ended}");
        let x = ended["state"]["origin"][0].as_f64().unwrap();
        assert!(x > 96.0, "{game:?}: it ended over the pit: {ended}");
    }
}

// spec AGPLAY-4.14: a walk whose frames run out with the player still in the air after the
// monster spawned in the pit came into sight ends `foe`, not `done`, in each game
#[test]
fn a_walk_out_of_frames_in_the_air_ends_with_the_end_kept() {
    let leapt = |host: &mut Host, frames: &mut u32, foe: &mut bool| {
        *frames += 1;
        let [x, _, z] = host.origin();
        if !*foe && x > 0.0 && z > 40.0 {
            spawned(host, "monster_thing", PIT);
            *foe = true;
        }
    };
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let (mut frames, mut foe) = (0, false);
        let mut at_spawn = None;
        walked_with(&mut host, &json!({ "point": FAR }), |host| {
            leapt(host, &mut frames, &mut foe);
            if foe && at_spawn.is_none() {
                at_spawn = Some(frames);
            }
        });
        let asked = at_spawn.unwrap() + SENDS;
        let mut host = on_course(spec);
        let (mut frames, mut foe) = (0, false);
        let (ended, _) = walked_with(
            &mut host,
            &json!({ "point": FAR, "frames": asked }),
            |host| leapt(host, &mut frames, &mut foe),
        );
        assert_eq!(ended["frames"], asked, "{game:?}: {ended}");
        assert_eq!(ended["state"]["on_ground"], false, "{game:?}: {ended}");
        assert_eq!(ended["end"], "foe", "{game:?}: {ended}");
    }
}

// spec AGPLAY-4.16: a player swimming in the pool, 31 above the graph's place under the water,
// dives to it, holding `movedown`, rather than taking it from where it swims, in each game
#[test]
fn a_walk_dives_to_a_place_under_water() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let swimming = json!({ "origin": [576.0, 64.0, -30.0], "angles": [0, 0, 0] });
        host.call("player/spawn_at", &swimming);
        host.call("advance", &json!({ "frames": SENDS }));
        let (ended, _) = walked(&mut host, &json!({ "point": [576.0, 64.0, -61.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let z = ended["state"]["origin"][2].as_f64().unwrap();
        assert!(z < -43.0, "{game:?}: it stayed up at {z}: {ended}");
    }
}

// spec AGPLAY-4.15: a player falling into the pit walks from where it lands, the pit's
// bottom, so a walk back to the start, which no route leads out of the pit to, has none, though
// the start's floor is nearer the player as it falls than the pit's bottom, in each game
#[test]
fn a_walk_starts_where_a_falling_player_lands() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let over = json!({ "origin": [48.0, 0.0, 120.0], "angles": [0, 0, 0] });
        host.call("player/spawn_at", &over);
        host.call("advance", &json!({ "frames": SENDS }));
        assert!(host.origin()[2] > 64.0, "{game:?}: the player landed");
        let (ended, _) = walked(&mut host, &json!({ "point": [-448.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
    }
}

// spec AGPLAY-4.10: a foe a digest has listed ends a walk as it comes back into sight only
// within AGPLAY_KNOWN_FOE_NEAR: the monster in the pit is listed while the player stands beside
// it, and once the player is back at the start, where the floor hides it, the walk past it ends
// on it as the pit's edge shows it, near, in each game
#[test]
fn a_foe_listed_before_ends_a_walk_as_it_comes_back_near() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let foe = spawned(&mut host, "monster_thing", PIT);
        let to = |host: &mut Host, origin: [f32; 3]| {
            let at = json!({ "origin": origin, "angles": [0, 0, 0] });
            host.call("player/spawn_at", &at);
            host.call("advance", &json!({ "frames": SENDS }));
        };
        to(&mut host, [16.0, 64.0, -168.0]);
        let beside = super::view::state(&mut host, None);
        assert_eq!(
            beside["view"]["foes"][0]["edict"], foe,
            "{game:?}: {beside}"
        );
        to(&mut host, [-448.0, 0.0, 24.0]);
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "foe", "{game:?}: {ended}");
        let near = ended["state"]["view"]["foes"][0]["distance"]
            .as_f64()
            .unwrap();
        assert!(near <= KNOWN_FOE_NEAR, "{game:?}: {ended}");
    }
}

// spec AGPLAY-3.10: a walk ends with `death` when the player dies with no damage sent, and
// with `level_end` when the level's end shows, the player having walked on toward the far point
// until then, in each game
#[test]
fn a_walk_ends_when_the_player_stops_playing() {
    let cases: [Ending; 2] = [
        (
            "death",
            |host| {
                spawned(host, "doom", [-448.0, 0.0, 64.0]);
            },
            json!({ "point": FAR }),
        ),
        (
            "level_end",
            |host| {
                spawned(host, "ender", [-448.0, 0.0, 64.0]);
            },
            json!({ "point": FAR }),
        ),
    ];
    for spec in COURSES {
        for (end, prepare, params) in &cases {
            let mut host = on_course(spec);
            prepare(&mut host);
            let (ended, origins) = walked(&mut host, params);
            assert_eq!(ended["end"], *end, "{:?}: {ended}", spec.game);
            assert!(
                ended["frames"].as_u64().unwrap() > 1,
                "{:?}: {ended}",
                spec.game
            );
            assert!(
                origins.len() < 72,
                "{:?}: ran on {}",
                spec.game,
                origins.len()
            );
            assert!(ended["route"].is_object(), "{:?}: {ended}", spec.game);
        }
    }
}

// spec AGPLAY-4.10: a foe in sight when the walk begins, far off, does not end it until it comes
// within AGPLAY_KNOWN_FOE_NEAR: the walk toward the far point goes on to the monster in its way
// and ends on it there, at that distance and not before, in each game
#[test]
fn a_foe_in_sight_at_the_start_ends_a_walk_only_once_near() {
    // How far a walk goes in two frames, at 320 units a second and 72 frames a second:
    // QuakeWorld's server sends its client a foe's place every other frame or so.
    const FRAME_STRIDE: f64 = 10.0;
    // AGPLAY-4.23: how far it then goes while it stops.
    const STOPPING: f64 = 24.0;
    for spec in COURSES {
        let mut host = on_course(spec);
        let foe = spawned(&mut host, "monster_thing", [224.0, 0.0, 24.0]);
        // AGPLAY-5.5: in sight once the client has been sent it.
        host.call("advance", &json!({ "frames": SENDS }));
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        let foes = &ended["state"]["view"]["foes"];
        assert_eq!(foes[0]["edict"], foe, "{:?}: {ended}", spec.game);
        assert_eq!(ended["end"], "foe", "{:?}: {ended}", spec.game);
        let near = foes[0]["distance"].as_f64().unwrap();
        assert!(
            (KNOWN_FOE_NEAR - FRAME_STRIDE - STOPPING..=KNOWN_FOE_NEAR).contains(&near),
            "{:?}: {ended}",
            spec.game
        );
    }
}

// spec AGPLAY-4.24: with `foes` `pass` a walk goes on past a monster coming into sight, which
// ends one without, to its place, and through damage after damage until the player dies, in each
// game
#[test]
fn a_walk_passes_foes_and_goes_through_damage() {
    for spec in COURSES {
        let game = spec.game;
        let pass = json!({ "point": FAR, "foes": "pass" });
        let mut host = on_course(spec);
        spawned(&mut host, "monster_thing", PIT);
        let (ended, _) = walked(&mut host, &pass);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        // It hurts the player again and again, until it dies.
        let mut host = on_course(spec);
        spawned(&mut host, "pain", [-128.0, 0.0, 24.0]);
        let (ended, _) = walked(&mut host, &pass);
        assert_eq!(ended["end"], "death", "{game:?}: {ended}");
        let hurt = ended["state"]["hurt"].as_array().map_or(0, Vec::len);
        assert!(hurt > 1, "{game:?}: {ended}");
    }
}

// spec AGPLAY-4.12: a walk's answer gives its route's length, no shorter than the straight
// distance from where it started, and how far from the place it ended: near once arrived, far
// once stopped by a monster in the way coming near; one with no route gives none, in each game
#[test]
fn a_walk_says_how_long_its_route_was_and_how_near_it_got() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let start = host.origin();
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        let route = &ended["route"];
        let number = |key: &str| route[key].as_f64().unwrap() as f32;
        let straight = start
            .iter()
            .zip(FAR)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt();
        assert!(
            (number("straight") - straight).abs() < 0.5,
            "{game:?}: {ended}"
        );
        assert!(number("length") >= straight, "{game:?}: {ended}");
        assert!(number("left") < 64.0, "{game:?}: {ended}");
        let mut host = on_course(spec);
        spawned(&mut host, "monster_thing", [224.0, 0.0, 24.0]);
        host.call("advance", &json!({ "frames": SENDS }));
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "foe", "{game:?}: {ended}");
        assert!(
            ended["route"]["left"].as_f64().unwrap() > 512.0,
            "{game:?}: {ended}"
        );
        // Far outside the level, with no place of the graph near it.
        let (ended, _) = walked(&mut host, &json!({ "point": [4096.0, 4096.0, 4096.0] }));
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
        assert!(ended.get("route").is_none(), "{game:?}: {ended}");
    }
}

// spec AGPLAY-4.10: damage read on the frame a foe comes into sight ends the walk with `damage`,
// in Quake and Hexen II; QuakeWorld's client reads the damage some frames after the server
// deals it, from the server's next packet to it, so the two never hold on one frame there
#[test]
fn damage_comes_before_a_foe_seen_on_the_same_frame() {
    for spec in COURSES {
        match spec.game {
            GameKind::Quake | GameKind::Hexen2 => {}
            GameKind::QuakeWorld => continue,
        }
        let ended = ended_as(
            spec,
            |host| {
                spawned(host, "ambush", [-128.0, 0.0, 24.0]);
            },
            &json!({ "point": FAR }),
        );
        assert_eq!(ended["end"], "damage", "{:?}: {ended}", spec.game);
    }
}

// spec AGPLAY-4.31: a graph a walk made is made again from the next compiled map the level
// runs, as map/swap gives it: with the lift gone, no route leads to the high floor, in each game
#[test]
fn the_graph_is_made_again_from_the_next_map() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let (ended, _) = walked(&mut host, &json!({ "point": [160.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let mut no_lift = course();
        no_lift
            .entities
            .retain(|entity| entity.value(b"classname") != Some(b"func_plat".as_slice()));
        host.world.game.set_map_bsp(compiled(game, &no_lift));
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
    }
}

// spec BOT-2.11: a lift whose QuakeC takes it to be drawn at its bottom, as Arcane Dimensions'
// with spawnflags 16, is ridden from there to 128 above, in each game
#[test]
fn a_walk_rides_a_lift_drawn_at_its_bottom() {
    for spec in COURSES {
        let mut low = course();
        for entity in &mut low.entities {
            if entity.value(b"classname") == Some(b"func_plat".as_slice()) {
                let deck = cuboid([864.0, -128.0, -8.0], [992.0, 128.0, 0.0]);
                let keys = [("height", "128"), ("spawnflags", "16")];
                *entity = self::entity("func_plat", &keys, vec![deck]);
            }
        }
        let mut host = on_map(spec, "low", &low);
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "arrived", "{:?}: {ended}", spec.game);
    }
}

// spec BOT-2.13, BOT-4.8: a lift with a trigger of its own, over the far 32 of its 128 alone, as
// Copper's plats may name one, is ridden from where the player touches that, in each game
#[test]
fn a_walk_rides_a_lift_from_its_own_trigger() {
    for spec in COURSES {
        let mut far = course();
        for entity in &mut far.entities {
            if entity.value(b"classname") == Some(b"func_plat".as_slice()) {
                entity.set(b"spawnflags", b"32").unwrap();
            }
        }
        let mut host = on_map(spec, "far", &far);
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "arrived", "{:?}: {ended}", spec.game);
    }
}

// spec BOT-4.11: a walk whose route crosses the top of a lift goes down with the lift when that
// leaves on the way, and walks off it unhurt, in each game
#[test]
fn a_walk_goes_back_down_a_lift() {
    let before_it = json!({ "point": [800.0, 0.0, 24.0] });
    for spec in COURSES {
        let game = spec.game;
        let mut held = course();
        for entity in &mut held.entities {
            if entity.value(b"classname") == Some(b"func_plat".as_slice()) {
                entity.set(b"spawnflags", b"128").unwrap();
            }
        }
        let mut host = on_map(spec, "down", &held);
        let (up, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(up["end"], "arrived", "{game:?}: {up}");
        let (mut down, _) = walked(&mut host, &before_it);
        if down["end"] == "done" {
            (down, _) = walked(&mut host, &before_it);
        }
        assert_eq!(down["end"], "arrived", "{game:?}: {down}");
        let health = |ended: &Value| ended["state"]["bar"]["health"].clone();
        assert_eq!(health(&down), health(&up), "{game:?}: {down}");
    }
}

// spec BOT-2.20: a trigger in a lift's shaft, which the player passes through as the lift carries it
// up, fires: the door it opens leads off the lift's top. From the raised lift a walk to the floor past
// that door arrives, and a walk to an item there takes it, in each game. The level is e1m1's, whose
// secret door by the green armour opens so (L-251)
#[test]
fn a_walk_leaves_a_lift_by_the_door_its_ride_opened() {
    let mut map = course();
    for entity in &mut map.entities {
        if entity.value(b"classname") == Some(b"func_plat".as_slice()) {
            entity.set(b"spawnflags", b"128").unwrap();
        }
    }
    let door = [("targetname", "gate"), ("angle", "-1")];
    let slab = cuboid([992.0, -128.0, 128.0], [1008.0, 128.0, 256.0]);
    map.push_entity(entity("func_door", &door, vec![slab]));
    // Inside the shaft, so a player who falls beside the lift does not touch it, and above where
    // a jump from the lift at its bottom reaches, below its top.
    let shaft = cuboid([880.0, -112.0, 112.0], [976.0, 112.0, 120.0]);
    map.push_entity(entity(
        "trigger_multiple",
        &[("target", "gate")],
        vec![shaft],
    ));
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "gate", &map);
        let (mut ended, _) = walked(&mut host, &json!({ "point": [928.0, 0.0, 152.0] }));
        // Hexen II's slower player takes more than a walk's frames to get there.
        if ended["end"] == "done" {
            (ended, _) = walked(&mut host, &json!({ "point": [928.0, 0.0, 152.0] }));
        }
        assert_eq!(ended["end"], "arrived", "{game:?}, onto the lift: {ended}");
        assert!(host.origin()[2] > 150.0, "{game:?}: {:?}", host.origin());
        let item = spawned(&mut host, "item_thing", [1100.0, 64.0, 129.0]);
        listed(&mut host, item);
        let (ended, _) = walked(&mut host, &json!({ "point": [1100.0, -64.0, 152.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}, off the lift: {ended}");
        let (ended, _) = walked(&mut host, &json!({ "edict": item }));
        assert_eq!(ended["end"], "arrived", "{game:?}, to the item: {ended}");
        let place = [1100.0, 64.0, 129.0 + 1.0 + 24.0];
        assert!(
            distance(host.origin(), place) < TOUCHING,
            "{game:?}: {:?}",
            host.origin()
        );
    }
}

// spec BOT-2.27: a gold key door across the corridor, with its key on the start's side, is shut to
// a player without the key: a walk past it has no route and stays on the start's side. Once the
// player holds the key, the walk
// touches the door open and arrives, in Quake and QuakeWorld (e2m1, e4m1)
#[test]
fn a_walk_goes_through_a_key_door_only_with_its_key() {
    let mut map = course();
    let slab = cuboid([-208.0, -128.0, 0.0], [-192.0, 128.0, 384.0]);
    let door = [("spawnflags", "8"), ("angle", "-1")];
    map.push_entity(entity("func_door", &door, vec![slab]));
    // The key lies on the start's side, so the level holds the way past the door.
    map.push_entity(entity("item_key2", &[("origin", "-400 96 24")], Vec::new()));
    let past = json!({ "point": [-96.0, 0.0, 24.0] });
    for spec in COURSES.iter().filter(|spec| spec.game != GameKind::Hexen2) {
        let game = spec.game;
        let mut host = on_map(*spec, "key", &map);
        let (ended, _) = walked(&mut host, &past);
        assert_eq!(ended["end"], "no_route", "{game:?}, no key: {ended}");
        assert!(host.origin()[0] < -208.0, "{game:?}: {:?}", host.origin());
        spawned(&mut host, "key_give", [0.0; 3]);
        let (ended, _) = walked(&mut host, &past);
        assert_eq!(ended["end"], "arrived", "{game:?}, with the key: {ended}");
    }
}

// spec AGPLAY-4.30: a door that only a trigger opens is gone through by a walk that goes to the
// trigger first: with the trigger across the corridor before the door, or in a dead end behind the
// start, in each game
// (L-252)
#[test]
fn a_walk_goes_through_a_shut_door_by_its_trigger() {
    let course_with = |trigger: Brush| {
        let mut map = course();
        let slab = cuboid([-208.0, -128.0, 0.0], [-192.0, 128.0, 192.0]);
        let door = [("targetname", "gate"), ("angle", "-1")];
        map.push_entity(entity("func_door", &door, vec![slab]));
        map.push_entity(entity(
            "trigger_multiple",
            &[("target", "gate")],
            vec![trigger],
        ));
        map
    };
    let before = course_with(cuboid([-300.0, -128.0, 0.0], [-260.0, 128.0, 64.0]));
    // Out of the start's reach.
    let behind = course_with(cuboid([-528.0, -64.0, 0.0], [-480.0, 64.0, 64.0]));
    let past = json!({ "point": [-100.0, 0.0, 24.0] });
    for spec in COURSES {
        let game = spec.game;
        for (case, map) in [("before", &before), ("behind", &behind)] {
            let mut host = on_map(spec, case, map);
            let (ended, _) = walked(&mut host, &past);
            assert_eq!(ended["end"], "arrived", "{game:?}, {case}: {ended}");
        }
    }
}

// spec AGPLAY-4.30, BOT-11.1, BOT-11.2, BOT-11.4: a door that only the level's QuakeC opens, from a
// trigger or a lever in a dead end behind the start that names no target, is gone through by a walk
// that goes to the opener first: one the touch removes, and one it moves away from where it was, in
// each game
#[test]
fn a_walk_sets_off_what_the_quakec_opens_its_way_with() {
    let course_with = |opener: Entity, wait: &str| {
        let mut map = course();
        let slab = cuboid([-208.0, -128.0, 0.0], [-192.0, 128.0, 192.0]);
        let door = [("targetname", "gate"), ("angle", "-1"), ("wait", wait)];
        map.push_entity(entity("func_door", &door, vec![slab]));
        map.push_entity(opener);
        map
    };
    let trigger = cuboid([-528.0, -64.0, 0.0], [-480.0, 64.0, 64.0]);
    let lever = cuboid([-512.0, -16.0, 0.0], [-496.0, 16.0, 48.0]);
    let opener = |class: &str, brush: &Brush| entity(class, &[], vec![brush.clone()]);
    let openers = [
        (
            "trigger",
            course_with(opener("trigger_multiple", &trigger), "0"),
        ),
        ("lever", course_with(opener("func_lever", &lever), "0")),
        (
            "moved",
            course_with(opener("trigger_multiple", &trigger), "30"),
        ),
    ];
    let past = json!({ "point": [-100.0, 0.0, 24.0] });
    for spec in COURSES {
        let game = spec.game;
        for (case, map) in &openers {
            let mut host = on_map(spec, case, map);
            let (ended, _) = walked(&mut host, &past);
            assert_eq!(ended["end"], "arrived", "{game:?}, {case}: {ended}");
            assert!(
                host.origin()[0] > -150.0,
                "{game:?}, {case}: {:?}",
                host.origin()
            );
        }
    }
}

/// A floor whose way down to a room under it is a shaft 128 square at x 0 to 128, stopped by a
/// door 16 thick at the floor's top that goes down 192 to the room's floor, with a lever at the
/// start that sends it down: the room is reached only on the door.
fn shaft() -> MapFile {
    let (west, east, wide, high, wall) = (-512.0, 512.0, 128.0, 256.0, 16.0);
    let brushes = vec![
        cuboid(
            [west - wall, -wide - wall, -240.0],
            [east + wall, wide + wall, -224.0],
        ),
        cuboid(
            [west - wall, -wide - wall, high],
            [east + wall, wide + wall, high + wall],
        ),
        cuboid(
            [west - wall, -wide - wall, -224.0],
            [west, wide + wall, high],
        ),
        cuboid(
            [east, -wide - wall, -224.0],
            [east + wall, wide + wall, high],
        ),
        cuboid([west, -wide - wall, -224.0], [east, -wide, high]),
        cuboid([west, wide, -224.0], [east, wide + wall, high]),
        // The floor west of the shaft, the room's floor, the floor over the room, and the floor
        // and wall east of the room.
        cuboid([west, -wide, -224.0], [0.0, wide, 0.0]),
        cuboid([0.0, -wide, -224.0], [384.0, wide, -208.0]),
        cuboid([128.0, -wide, -96.0], [384.0, wide, 0.0]),
        cuboid([384.0, -wide, -224.0], [east, wide, 0.0]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    let door = [
        ("targetname", "gate"),
        ("angle", "-2"),
        ("lip", "-176"),
        ("wait", "30"),
    ];
    let slab = cuboid([0.0, -wide, -16.0], [128.0, wide, 0.0]);
    file.push_entity(entity("func_door", &door, vec![slab]));
    let lever = cuboid([-512.0, -16.0, 0.0], [-496.0, 16.0, 48.0]);
    file.push_entity(entity("func_lever", &[], vec![lever]));
    file
}

/// A square room 512 across, cut corner to corner by a shut door: a slab 16 thick from its
/// north-west corner to its south-east, named, so no touch opens it (`LinkDoors`), and fired by
/// nothing. Its box is the whole room. The room's middle is [`DIAGONAL_MIDDLE`], so the
/// player's start, at -448 0 24, is in its north-east half, inside the door's box.
fn cut_corner_to_corner() -> MapFile {
    let [mx, my] = DIAGONAL_MIDDLE;
    let (half, high, wall) = (256.0, 256.0, 16.0);
    let room = |min: [f64; 2], max: [f64; 2], z: [f64; 2]| {
        cuboid(
            [mx + min[0], my + min[1], z[0]],
            [mx + max[0], my + max[1], z[1]],
        )
    };
    let (out, wide) = (half + wall, [-half - wall, half + wall]);
    let brushes = vec![
        room([wide[0]; 2], [wide[1]; 2], [-wall, 0.0]),
        room([wide[0]; 2], [wide[1]; 2], [high, high + wall]),
        room([-out, -out], [-half, out], [0.0, high]),
        room([half, -out], [out, out], [0.0, high]),
        room([-half, -out], [half, -half], [0.0, high]),
        room([-half, half], [half, out], [0.0, high]),
    ];
    let corners: Vec<DVec3> = [
        [-half - 8.0, half],
        [-half + 8.0, half],
        [half - 8.0, -half],
        [half + 8.0, -half],
    ]
    .into_iter()
    .flat_map(|[x, y]| {
        [
            DVec3::new(mx + x, my + y, 0.0),
            DVec3::new(mx + x, my + y, high),
        ]
    })
    .collect();
    let slab = Brush::convex_hull(&corners, &surface("rock")).unwrap();
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "func_door",
        &[("targetname", "never"), ("angle", "-1")],
        vec![slab],
    ));
    file
}

/// The middle of [`cut_corner_to_corner`]'s room.
const DIAGONAL_MIDDLE: [f64; 2] = [-598.0, -150.0];

// spec BOT-2.23: a shut door on the diagonal keeps out the moves through its slab, not every
// move into its box, so a walk in its box on one side of it goes to another point on that side,
// in each game (a generated Hexen II level's door across a passage on the diagonal)
#[test]
fn a_walk_beside_a_diagonal_door_goes_round_in_its_box() {
    let map = cut_corner_to_corner();
    let [mx, my] = DIAGONAL_MIDDLE;
    let beside = json!({ "point": [mx + 200.0, my - 100.0, 24.0] });
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "diagonal", &map);
        let (ended, _) = walked(&mut host, &beside);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec AGPLAY-4.30, BOT-11.1, BOT-2.7: a walk to the room under a door that a lever sends down
// presses the lever, rides the door down and arrives, in each game (L-257, e1m1's lift)
#[test]
fn a_walk_rides_down_on_a_door_a_lever_lowers() {
    let map = shaft();
    let below = json!({ "point": [300.0, 0.0, -184.0] });
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "shaft", &map);
        let (ended, _) = walked(&mut host, &below);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let [x, _, z] = host.origin();
        assert!(x > 150.0 && z < -150.0, "{game:?}: {:?}", host.origin());
    }
}

// spec AGPLAY-4.30: a lever that did nothing as the level's openings were measured, the door it
// lowers being down already, is measured again by a walk that needs it once the door has come back,
// in each game
#[test]
fn a_lever_in_use_when_first_measured_is_found_later() {
    let mut map = shaft();
    for entity in &mut map.entities {
        if entity.value(b"classname") == Some(b"func_door".as_slice()) {
            entity.set(b"wait", b"3").unwrap();
            entity.set(b"again", b"1").unwrap();
        }
    }
    let below = json!({ "point": [300.0, 0.0, -184.0] });
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "shaft", &map);
        // Back into the lever, before any walk or digest measures it.
        host.call("input", &json!({ "buttons": ["back"] }));
        host.call("advance", &json!({ "frames": 60 }));
        host.call("input", &json!({ "buttons": [] }));
        super::view::state(&mut host, None);
        host.call("advance", &json!({ "frames": 500 }));
        let (ended, _) = walked(&mut host, &below);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec AGPLAY-4.31, AGPLAY-4.10: a walk to a button on a wall goes to the floor before its face, not
// to a ledge beside it nearer the button's place but walled off from it, and presses it, in each
// game (e1m1's three buttons)
#[test]
fn a_walk_to_a_button_goes_before_its_face() {
    // In sight of the button from the ledge, but in the way of a player's box.
    let pillar = cuboid([-48.0, 20.0, 0.0], [-20.0, 28.0, 128.0]);
    let ledge = cuboid([-64.0, 28.0, 0.0], [0.0, 96.0, 32.0]);
    let button = cuboid([-8.0, -16.0, 40.0], [0.0, 16.0, 72.0]);
    let map = halved(vec![
        entity("func_group", &[], vec![pillar, ledge]),
        entity("func_button", &[], vec![button]),
    ]);
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "face", &map);
        let state = super::view::state(&mut host, Some(4096.0));
        let button = state["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entity| entity["classname"] == "func_button")
            .map(|entity| entity["edict"].as_u64().unwrap())
            .unwrap();
        let (ended, _) = walked(&mut host, &json!({ "edict": button }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let [x, y, _] = host.origin();
        assert!(x > -40.0 && y.abs() < 32.0, "{game:?}: {:?}", host.origin());
    }
}

// spec AGPLAY-4.32: a walk to a button that opens when shot, high on a wall with no floor within
// reach of it, goes to a place the player's gun has a clear shot at it from, in each game (e1m4's
// two buttons that bring its bridge)
#[test]
fn a_walk_to_a_shot_button_goes_where_it_is_shot_from() {
    let button = cuboid([-216.0, 120.0, 200.0], [-184.0, 128.0, 232.0]);
    let map = halved(vec![entity(
        "func_button",
        &[("health", "1")],
        vec![button],
    )]);
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "shot", &map);
        let state = super::view::state(&mut host, Some(4096.0));
        let button = state["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entity| entity["classname"] == "func_button")
            .map(|entity| entity["edict"].as_u64().unwrap())
            .unwrap();
        let (ended, _) = walked(&mut host, &json!({ "edict": button }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let state = super::view::state(&mut host, Some(4096.0));
        let shot = state["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entity| entity["edict"] == button)
            .map(|entity| entity["shot"].clone());
        assert_eq!(shot, Some(json!("clear")), "{game:?}: {:?}", host.origin());
    }
}

// spec AGPLAY-4.27: a walk stuck at a door that shut again before it came there plans its route
// again from where the player is, back by the trigger and through, in each game
#[test]
fn a_walk_goes_back_to_a_trigger_once_its_door_has_shut() {
    let mut map = course();
    let slab = cuboid([-208.0, -128.0, 0.0], [-192.0, 128.0, 192.0]);
    let door = [("targetname", "gate"), ("angle", "-1"), ("wait", "0.5")];
    map.push_entity(entity("func_door", &door, vec![slab]));
    let trigger = cuboid([-528.0, -64.0, 0.0], [-480.0, 64.0, 64.0]);
    map.push_entity(entity(
        "trigger_multiple",
        &[("target", "gate")],
        vec![trigger],
    ));
    let past = json!({ "point": [-100.0, 0.0, 24.0] });
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "shuts", &map);
        let (ended, _) = walked(&mut host, &past);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec AGPLAY-4.27: a walk plans again once for each move at a shut door: a door that shuts each
// time before the player comes to it ends the walk as stuck, in each game
#[test]
fn a_walk_plans_again_once_at_a_door() {
    let mut map = course();
    let slab = cuboid([-208.0, -128.0, 0.0], [-192.0, 128.0, 192.0]);
    let door = [
        ("targetname", "gate"),
        ("angle", "-1"),
        ("wait", "0.1"),
        ("again", "1"),
    ];
    map.push_entity(entity("func_door", &door, vec![slab]));
    let trigger = cuboid([-528.0, -64.0, 0.0], [-480.0, 64.0, 64.0]);
    map.push_entity(entity(
        "trigger_multiple",
        &[("target", "gate")],
        vec![trigger],
    ));
    let past = json!({ "point": [-100.0, 0.0, 24.0] });
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "shuts", &map);
        let (ended, _) = walked(&mut host, &past);
        assert_eq!(ended["end"], "stuck", "{game:?}: {ended}");
    }
}

// No spec statement: L-256, from the foot of a lift that was sent up, a walk to another place on
// the same floor arrives, and a walk to the floor above waits for the lift and rides it, in each
// game
#[test]
fn a_walk_from_the_foot_of_a_raised_lift_arrives() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let (ended, _) = walked(&mut host, &json!({ "point": [800.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}, to the foot: {ended}");
        spawned(&mut host, "lift_up", [0.0; 3]);
        host.call("advance", &json!({ "frames": 100 }));
        for point in [[760.0, 96.0, 24.0], FAR] {
            let (mut ended, _) = walked(&mut host, &json!({ "point": point }));
            if ended["end"] == "done" {
                (ended, _) = walked(&mut host, &json!({ "point": point }));
            }
            assert_eq!(ended["end"], "arrived", "{game:?}, to {point:?}: {ended}");
        }
        let [x, _, z] = host.origin();
        assert!(x > 1100.0 && z > 150.0, "{game:?}: {:?}", host.origin());
    }
}

// spec BOT-4.22: from under a lift that was sent up, whose trigger the player touches and so holds
// it there, a walk to a place on the same floor and one to the floor above step clear, let the lift
// come down and arrive, in each game (L-256)
#[test]
fn a_walk_from_under_a_raised_lift_steps_clear_of_it() {
    for spec in COURSES {
        let game = spec.game;
        for point in [[760.0, 96.0, 24.0], FAR] {
            let mut map = course();
            for entity in &mut map.entities {
                if entity.value(b"classname") == Some(b"func_plat".as_slice()) {
                    entity.set(b"spawnflags", b"128").unwrap();
                }
            }
            let mut host = on_map(spec, "under", &map);
            let (ended, _) = walked(&mut host, &json!({ "point": [800.0, 0.0, 24.0] }));
            assert_eq!(ended["end"], "arrived", "{game:?}, to the foot: {ended}");
            spawned(&mut host, "lift_up", [0.0; 3]);
            host.call("advance", &json!({ "frames": 100 }));
            let under = json!({ "type": "vector", "value": [928.0, 0.0, host.origin()[2]] });
            let put = json!({ "edict": 1, "field": "origin", "value": under });
            let id = Id::Number(8000);
            assert!(matches!(
                host.world.game.call(&id, "field/set", &put),
                Answer::Now(Ok(_))
            ));
            host.call("advance", &json!({ "frames": 20 }));
            assert!(host.origin()[2] < 60.0, "{game:?}: {:?}", host.origin());
            let (mut ended, _) = walked(&mut host, &json!({ "point": point }));
            if ended["end"] == "done" {
                (ended, _) = walked(&mut host, &json!({ "point": point }));
            }
            assert_eq!(ended["end"], "arrived", "{game:?}, to {point:?}: {ended}");
        }
    }
}

// No spec statement: L-259, a walk from a plat standing at its top, with a wall over the shaft's
// low side so that riding is the only way down, rides the plat down and arrives on the floor
// below, in each game: Hexen II's player has its origin at its feet, where Quake's is 24 above
#[test]
fn a_walk_rides_a_plat_down_from_its_top() {
    let mut walled = course();
    let wall = cuboid([848.0, -128.0, 112.0], [864.0, 128.0, 384.0]);
    if let Some(world) = walled.entities.first_mut() {
        world.items.push(Item::Brush(wall));
    }
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "walled", &walled);
        let (ended, _) = walked(&mut host, &json!({ "point": [928.0, 0.0, 152.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}, up: {ended}");
        assert!(host.origin()[2] > 120.0, "{game:?}: {:?}", host.origin());
        let (mut ended, _) = walked(&mut host, &json!({ "point": [800.0, 0.0, 24.0] }));
        if ended["end"] == "done" {
            (ended, _) = walked(&mut host, &json!({ "point": [800.0, 0.0, 24.0] }));
        }
        assert_eq!(ended["end"], "arrived", "{game:?}, down: {ended}");
        let [x, _, z] = host.origin();
        assert!(x < 864.0 && z < 40.0, "{game:?}: {:?}", host.origin());
    }
}

// spec BOT-2.7: a lift that waits at its top until something fires it is not walked under, so there
// is no route up by it until it is down, in each game
#[test]
fn a_walk_waits_for_a_lift_to_be_fired() {
    for spec in COURSES {
        let game = spec.game;
        let mut waits = course();
        for entity in &mut waits.entities {
            if entity.value(b"classname") == Some(b"func_plat".as_slice()) {
                entity.set(b"spawnflags", b"64").unwrap();
                entity.set(b"targetname", b"lift").unwrap();
            }
        }
        let firer = [("target", "lift"), ("origin", "-400 0 24")];
        waits.push_entity(entity("misc_firer", &firer, Vec::new()));
        let mut host = on_map(spec, "waits", &waits);
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
        spawned(&mut host, "lift_down", [0.0; 3]);
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec BOT-2.7, BOT-4.9: a lift once fired comes back down by itself, so a walk asked for while it
// rises, or while it waits at its top, waits clear of it and rides it, in each game
#[test]
fn a_walk_waits_for_a_fired_lift_to_come_back() {
    for spec in COURSES {
        for risen in [1, 100] {
            let game = spec.game;
            let mut waits = course();
            for entity in &mut waits.entities {
                if entity.value(b"classname") == Some(b"func_plat".as_slice()) {
                    entity.set(b"spawnflags", b"64").unwrap();
                    entity.set(b"targetname", b"lift").unwrap();
                }
            }
            let firer = [("target", "lift"), ("origin", "-400 0 24")];
            waits.push_entity(entity("misc_firer", &firer, Vec::new()));
            let mut host = on_map(spec, "waits", &waits);
            spawned(&mut host, "lift_up", [0.0; 3]);
            host.call("advance", &json!({ "frames": risen }));
            // The way there and the wait take Hexen II's slower player more than a walk's frames.
            let (mut ended, _) = walked(&mut host, &json!({ "point": FAR }));
            if ended["end"] == "done" {
                (ended, _) = walked(&mut host, &json!({ "point": FAR }));
            }
            assert_eq!(ended["end"], "arrived", "{game:?}, {risen}: {ended}");
        }
    }
}

// spec AGPLAY-4.31: a map given while the graph is made is made again, so the walk routes on
// it; spec AGPLAY-4.10: a level loaded while the graph is made ends the walk after no frame with
// `level_change`, in each game
#[test]
fn a_walk_waiting_for_its_graph_follows_the_level() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let asked = host
            .world
            .game
            .call(&Id::Number(1), "goto", &json!({ "point": FAR }));
        assert!(matches!(asked, Answer::Later));
        let mut no_lift = course();
        no_lift
            .entities
            .retain(|entity| entity.value(b"classname") != Some(b"func_plat".as_slice()));
        host.world.game.set_map_bsp(compiled(game, &no_lift));
        host.world.game.wait_for_bot_graph();
        host.frame();
        let responses = host.world.game.take_responses();
        let ended = responses[0].1.as_ref().unwrap();
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");

        let mut host = on_course(spec);
        let asked = host
            .world
            .game
            .call(&Id::Number(2), "goto", &json!({ "point": FAR }));
        assert!(matches!(asked, Answer::Later));
        host.call("console", &json!({ "command": "map course" }));
        let ended = (0..72)
            .find_map(|_| {
                host.frame();
                host.world.game.take_responses().into_iter().next()
            })
            .unwrap()
            .1
            .unwrap();
        assert_eq!(ended["end"], "level_change", "{game:?}: {ended}");
        assert_eq!(ended["frames"], 0);
    }
}

// spec AGPLAY-4.23: a player come to its place at a run is slower than 100 as the walk ends
// `arrived`, facing the way it ran, and slides less than a pace on; with the walk's last frame
// while it stops, the walk ends `arrived` too, and a walk a foe ends stops the same, in each game
#[test]
fn a_walk_stops_where_it_arrives() {
    for spec in COURSES {
        let game = spec.game;
        let walk = |frames: u64| {
            let mut host = on_map(spec, "halves", &halves());
            let params = json!({ "point": [-128.0, 0.0, 24.0], "frames": frames });
            let (ended, _) = walked(&mut host, &params);
            (host, ended)
        };
        let (mut host, ended) = walk(720);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let [x, y, _] = host.vector("velocity");
        assert!(x.hypot(y) < 100.0, "{game:?}: {x} {y}");
        let yaw = host.vector("v_angle")[1];
        assert!(yaw.abs() < 2.0, "{game:?}: it faces {yaw}");
        let at = host.origin();
        host.call("advance", &json!({ "frames": 36 }));
        assert!(distance(at, host.origin()) < 16.0, "{game:?}: it slid on");

        let frames = ended["frames"].as_u64().unwrap();
        let (cut, ended) = walk(frames - 1);
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let [x, y, _] = cut.vector("velocity");
        assert!(x.hypot(y) >= 100.0, "{game:?}: {x} {y}");

        let mut host = on_course(spec);
        spawned(&mut host, "monster_thing", [224.0, 0.0, 24.0]);
        let (ended, _) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "foe", "{game:?}: {ended}");
        let [x, y, _] = host.vector("velocity");
        assert!(x.hypot(y) < 100.0, "{game:?}: {x} {y}");
    }
}

// spec AGPLAY-4.16, AGPLAY-4.10: a walk that ends before its first frame, at the place already,
// runs no frame and lets go the buttons held before it, in each game
#[test]
fn a_walk_at_its_place_already_runs_no_frame() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        host.call("input", &json!({ "buttons": ["forward"] }));
        let at = host.origin();
        let (ended, _) = walked(&mut host, &json!({ "point": at }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert_eq!(ended["frames"], 0);
        host.call("advance", &json!({ "frames": 36 }));
        assert!(
            distance(at, host.origin()) < 1.0,
            "{game:?}: forward was still held"
        );
    }
}

// spec AGPLAY-4.31: with no place of the graph within AGPLAY_PLACE_REACH of the place, or no route
// from where the player stands to it, `goto` is answered after no frame with `no_route`;
// spec AGPLAY-4.10: every button is let go as a walk ends, in each game
#[test]
fn a_walk_with_no_route_runs_no_frame() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_course(spec);
        let (ended, _) = walked(&mut host, &json!({ "point": [-448.0, 0.0, 300.0] }));
        assert_eq!(
            ended["end"], "no_route",
            "{game:?}: high in the air: {ended}"
        );
        let (ended, _) = walked(&mut host, &json!({ "point": PIT }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let (rested, _) = host.call("advance", &json!({ "frames": 144 }));
        let before = host.origin();
        host.call("advance", &json!({ "frames": 72 }));
        assert!(
            distance(before, host.origin()) < 1.0,
            "{game:?}: a button was still held: {rested}"
        );
        let (ended, origins) = walked(&mut host, &json!({ "point": FAR }));
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
        assert_eq!(ended["frames"], 0);
        assert!(origins.len() <= 1, "{game:?}");
    }
}

// spec AGPLAY-4.22: a player put on a floor the spawn does not lead to, as by a lift left partway,
// walks about there, and its view lists the places there; the graph is made again once, not for
// each walk, and not while the player is in the air, in each game
#[test]
fn a_floor_the_spawn_does_not_lead_to_is_walked_from_where_the_player_is() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "halves", &halves());
        let (ended, _) = walked(&mut host, &json!({ "point": [-300.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert!(host.world.game.stood().is_empty(), "{game:?}");
        host.call("player/spawn_at", &json!({ "origin": [300.0, 0.0, 30.0] }));
        host.call("advance", &json!({ "frames": 36 }));
        let (ended, _) = walked(&mut host, &json!({ "point": [400.0, 64.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        let places = ended["state"]["view"]["places"].as_array().unwrap();
        assert!(!places.is_empty(), "{game:?}: {ended}");
        assert_eq!(host.world.game.stood().len(), 1, "{game:?}");
        let (ended, _) = walked(&mut host, &json!({ "point": [100.0, -64.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert_eq!(host.world.game.stood().len(), 1, "{game:?}");
    }
}

// spec AGPLAY-4.22: a player swimming where the spawn does not lead, who last stood on a door,
// whose `groundentity` the game leaves as it was, walks on from there; spec AGPLAY-4.23: and a walk
// that ends as it swims, with nothing under it to stop on, ends at its speed, in each game
#[test]
fn a_swimmer_is_walked_from_where_it_is_and_not_stopped() {
    let water = Brush::cuboid(
        DBounds::new(
            DVec3::new(16.0, -128.0, 0.0),
            DVec3::new(512.0, 128.0, 200.0),
        ),
        &surface("*water"),
    )
    .unwrap();
    let slab = cuboid([32.0, -32.0, 0.0], [96.0, 32.0, 16.0]);
    for spec in COURSES {
        let game = spec.game;
        let flooded = halved(vec![
            entity("func_group", &[], vec![water.clone()]),
            entity("func_door", &[("targetname", "slab")], vec![slab.clone()]),
            entity("light", &[("origin", "300 0 230")], Vec::new()),
        ]);
        let mut host = on_map(spec, "flooded", &flooded);
        let (ended, _) = walked(&mut host, &json!({ "point": [-300.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        host.call("player/spawn_at", &json!({ "origin": [64.0, 0.0, 42.0] }));
        host.call("advance", &json!({ "frames": 72 }));
        let swimming = json!({ "origin": [160.0, 0.0, 110.0], "angles": [0, 0, 0] });
        host.call("player/spawn_at", &swimming);
        host.call("advance", &json!({ "frames": SENDS }));
        let (ended, _) = walked(&mut host, &json!({ "point": [400.0, 0.0, 100.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert_eq!(host.world.game.stood().len(), 1, "{game:?}");
        // A foe comes into sight halfway back.
        let mut met = false;
        let (ended, _) = walked_with(
            &mut host,
            &json!({ "point": [100.0, 0.0, 100.0] }),
            |host| {
                if !met && host.origin()[0] < 300.0 {
                    met = true;
                    spawned(host, "monster_thing", [200.0, 64.0, 100.0]);
                }
            },
        );
        assert_eq!(ended["end"], "foe", "{game:?}: {ended}");
        let [x, y, _] = host.vector("velocity");
        assert!(x.hypot(y) >= 100.0, "{game:?}: stopped, {x} {y}");
    }
}

// spec AGPLAY-4.31: a point past a wall, though places of the start's room are within
// AGPLAY_PLACE_REACH of it, has no place in line with it, so `goto` is answered after no frame
// with `no_route`, while a point on the start's side of the wall is walked to, in each game
#[test]
fn a_place_behind_a_wall_is_not_gone_to() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "halves", &halves());
        let (ended, origins) = walked(&mut host, &json!({ "point": [20.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "no_route", "{game:?}: {ended}");
        assert!(origins.len() <= 1, "{game:?}");
        let (ended, _) = walked(&mut host, &json!({ "point": [-24.0, 0.0, 24.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec BOT-4.8: a walk to a chasm as wide as the graph leaps jumps it from the place at its
// edge, not before it, and clears it, in each game
#[test]
fn a_wide_chasm_is_leapt_from_its_edge() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "chasm", &chasm());
        let (ended, origins) = walked(&mut host, &json!({ "point": [448.0, 224.0, 24.0] }));
        let lowest = origins
            .iter()
            .map(|(origin, _)| origin[2])
            .fold(f32::INFINITY, f32::min);
        assert!(lowest > -40.0, "{game:?}: it fell into the chasm: {ended}");
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec BOT-4.8: a walker carried sideways as it jumps, 150 a second across a gap to a floor 64 wide
// or 320 up to a ledge 32 wide over a pit, takes the drift off in the air and lands on it, in each
// game
#[test]
fn a_jump_with_a_drift_lands_on_its_place() {
    for spec in COURSES {
        let game = spec.game;
        for (far, half, height, drift) in [(128.0, 32.0, 0.0, 150.0), (0.0, 16.0, 32.0, 320.0)] {
            let mut map = chasm_from(-512.0, [0.0, 480.0]);
            let pillar = cuboid([far, -half, -256.0], [480.0, half, height]);
            map.entities[0].items.push(Item::Brush(pillar));
            let mut host = on_map(spec, "drift", &map);
            let mut drifts = false;
            let point = json!({ "point": [far + 160.0, 0.0, height + 24.0] });
            let (ended, origins) = walked_with(&mut host, &point, |host| {
                let [x, _, z] = host.origin();
                if !drifts && x > -100.0 && z > 26.0 {
                    spawned(host, "shove", [0.0, drift, 0.0]);
                    drifts = true;
                }
            });
            assert!(drifts, "{game:?}: it never jumped: {ended}");
            let lowest = origins
                .iter()
                .map(|(origin, _)| origin[2])
                .fold(f32::INFINITY, f32::min);
            assert!(lowest > 0.0, "{game:?}, {height} high: it fell: {ended}");
            assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        }
    }
}

// spec BOT-4.8: a walker on a floor 48 long with a pit behind it, too slow for the chasm before it,
// does not go back off the floor to run up: it runs up from where the floor ends, in each game
#[test]
fn a_run_up_keeps_to_the_floor_behind() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "pillar", &chasm_from(-464.0, [-416.0, -256.0]));
        let (ended, origins) = walked(&mut host, &json!({ "point": [448.0, 0.0, 24.0] }));
        let lowest = origins
            .iter()
            .map(|(origin, _)| origin[2])
            .fold(f32::INFINITY, f32::min);
        assert!(lowest > -40.0, "{game:?}: it fell: {ended}");
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec BOT-4.8: a walker going to a point off the end of a beam as wide as a place's footing
// keeps to the line of the route along it and crosses it without falling, in each game
#[test]
fn a_narrow_beam_is_walked_along_its_line() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "beamed", &beamed(192.0));
        let (ended, origins) = walked(&mut host, &json!({ "point": [448.0, -224.0, 24.0] }));
        let lowest = origins
            .iter()
            .map(|(origin, _)| origin[2])
            .fold(f32::INFINITY, f32::min);
        assert!(lowest > -40.0, "{game:?}: it fell off the beam: {ended}");
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec BOT-4.13, BOT-4.14, BOT-4.15: a walker that climbs out of water on to a bank 32 wide lands
// on a ledge across a gap at its first jump, straight ahead or on a slant, where its speed would
// carry it off the bank on its way back to run up, and where it strikes the ledge's side, in each
// game
#[test]
fn a_ledge_across_a_gap_from_a_bank_is_leapt_at_once() {
    for spec in COURSES {
        let game = spec.game;
        for (gap, height) in [(42.0_f32, 32.0_f32), (46.0, 20.0), (46.0, 40.0)] {
            let mut host = on_map(spec, "banked", &banked(gap.into(), height.into()));
            for aside in [0.0_f32, 200.0] {
                let start = json!({ "origin": [-200.0, 0.0, -50.0], "angles": [0, 0, 0] });
                host.call("player/spawn_at", &start);
                host.call("advance", &json!({ "frames": SENDS }));
                let point = json!({ "point": [92.0 + gap, aside, height + 24.0] });
                let (ended, origins) = walked(&mut host, &point);
                let lowest = origins
                    .iter()
                    .filter(|(origin, _)| origin[0] > 32.0)
                    .map(|(origin, _)| origin[2])
                    .fold(f32::INFINITY, f32::min);
                let case = format!("{game:?}, {gap} across, {height} up, {aside} aside");
                assert!(lowest > 20.0, "{case}: it fell short: {ended}");
                assert_eq!(ended["end"], "arrived", "{case}: {ended}");
            }
        }
    }
}

// spec BOT-4.8: a walker that leaps at a full run on to a strip as wide as a player comes down on
// it and not over it, and walks on along it, in each game
#[test]
fn a_leap_comes_down_on_a_short_floor() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "stripped", &stripped());
        let (ended, origins) = walked(&mut host, &json!({ "point": [116.0, 200.0, 0.0] }));
        let lowest = origins
            .iter()
            .map(|(origin, _)| origin[2])
            .fold(f32::INFINITY, f32::min);
        assert!(lowest > -80.0, "{game:?}: it fell into a pit: {ended}");
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

// spec BOT-4.8: a walker jumps for a ledge only where the graph's move climbs more than a step:
// up a ramp, where a place ahead is more than a step above it, it runs on the slope, in each game
#[test]
fn a_ramp_is_run_up_not_jumped() {
    // How far above the slope a runner's origin rises at most, over the FEET it stands at, while
    // it is over the slope; past the top, its speed carries it up off the plateau a moment, as
    // the engine moves a runner off a slope, jump or none.
    const OVER_THE_SLOPE: f32 = 16.0;
    // Half the player's box across: it stands on the slope under the front of its box.
    const HALF: f32 = 16.0;
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "ramped", &ramped());
        let (ended, origins) = walked(&mut host, &json!({ "point": [560.0, 0.0, 216.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        for ([x, _, z], _) in origins.into_iter().filter(|([x, _, _], _)| *x < RAMP_END) {
            let slope = (x + HALF).clamp(0.0, RAMP_END) * RAMP_SLOPE + 24.0;
            assert!(
                z <= slope + OVER_THE_SLOPE,
                "{game:?}: {z} over {slope} at x {x}"
            );
        }
    }
}

// spec BOT-4.8: a walker that leaps from a beam's side to the far floor and lands past the
// leap's place walks on, rather than turning back for the place into the pit, in each game
#[test]
fn a_leap_landed_past_its_place_walks_on() {
    for spec in COURSES {
        let game = spec.game;
        let mut host = on_map(spec, "beamed", &beamed(128.0));
        let (ended, origins) = walked(&mut host, &json!({ "point": [448.0, -224.0, 24.0] }));
        let lowest = origins
            .iter()
            .map(|(origin, _)| origin[2])
            .fold(f32::INFINITY, f32::min);
        assert!(lowest > -40.0, "{game:?}: it fell into the pit: {ended}");
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
    }
}

/// The highest ledge the graph takes a jump to reach in `game` (`playable::JUMP`,
/// `playable::QW_JUMP`).
const fn highest_jump(game: GameKind) -> f32 {
    match game {
        GameKind::QuakeWorld => QW_JUMP,
        GameKind::Quake | GameKind::Hexen2 => JUMP,
    }
}

// spec BOT-4.8: a walk climbs a ledge as high as the graph takes a jump to reach with a jump,
// and has no route onto one a unit higher, in each game
#[test]
fn a_walk_jumps_onto_the_highest_ledge() {
    for spec in COURSES {
        let game = spec.game;
        let highest = highest_jump(game);
        for (height, end) in [(highest, "arrived"), (highest + 1.0, "no_route")] {
            let mut host = on_map(spec, "ledged", &ledged(f64::from(height)));
            let point = json!({ "point": [200.0, 0.0, height + 24.0] });
            let (ended, _) = walked(&mut host, &point);
            assert_eq!(ended["end"], end, "{game:?}, {height} high: {ended}");
        }
    }
}

// No spec statement: L-77, a player running into a ledge with jump held gets onto one as high as
// the graph takes a jump to reach, and not onto one a unit higher, in each game: the measure of
// `playable::QW_JUMP` for QuakeWorld's own `JumpButton`
#[test]
fn a_jump_reaches_the_graphs_jump_and_no_higher() {
    for spec in COURSES {
        let game = spec.game;
        let highest = highest_jump(game);
        for (height, onto) in [(highest, true), (highest + 1.0, false)] {
            let mut host = on_map(spec, "ledged", &ledged(f64::from(height)));
            let at = json!({ "origin": [-40.0, 0.0, 24.0], "angles": [0, 0, 0] });
            host.call("player/spawn_at", &at);
            host.call("advance", &json!({ "frames": SENDS }));
            host.call("input", &json!({ "buttons": ["forward"] }));
            host.call("advance", &json!({ "frames": 5 }));
            host.call("input", &json!({ "buttons": ["forward", "jump"] }));
            host.call("advance", &json!({ "frames": 150 }));
            let [x, _, _] = host.origin();
            assert_eq!(x > 0.0, onto, "{game:?}: a ledge {height} high");
        }
    }
}

// spec AGPLAY-4.17: a second walk or an advance while a walk runs, and a walk while a checkpoint
// waits, are refused with -32602; spec AGPLAY-3.8: so is a checkpoint while a walk waits for its
// graph, in each game
#[test]
fn a_walk_is_refused_while_another_runs() {
    for spec in COURSES {
        let mut host = on_course(spec);
        let game = &mut host.world.game;
        assert!(matches!(
            game.call(&Id::Number(1), "goto", &json!({ "point": FAR })),
            Answer::Later
        ));
        for (method, params) in [
            ("goto", json!({ "point": FAR })),
            ("advance", json!({ "frames": 1 })),
        ] {
            let Answer::Now(Err(refused)) = game.call(&Id::Number(2), method, &params) else {
                panic!("{method} was not refused");
            };
            assert_eq!(refused.code, ErrorCode::InvalidParams, "{method}");
        }
        let Answer::Now(Err(refused)) =
            game.call(&Id::Number(5), "checkpoint", &json!({ "name": "a" }))
        else {
            panic!("checkpoint was not refused while a walk waits for its graph");
        };
        assert_eq!(refused.code, ErrorCode::InvalidParams);
        let mut copying = on_course(spec);
        let game = &mut copying.world.game;
        assert!(matches!(
            game.call(&Id::Number(3), "checkpoint", &json!({ "name": "a" })),
            Answer::Later
        ));
        let Answer::Now(Err(refused)) = game.call(&Id::Number(4), "goto", &json!({ "point": FAR }))
        else {
            panic!("goto was not refused while a copy waits");
        };
        assert_eq!(refused.code, ErrorCode::InvalidParams);
    }
}

/// A host of `spec`'s game on `map`, loaded again once its console ran `settings`, as QuakeWorld's
/// server reads them when a level spawns.
fn on_map_with(spec: HostSpec, map: &MapFile, settings: &[(&str, f32)]) -> Host {
    /// Long enough for a QuakeWorld client to join the level.
    const JOINED: u32 = 120;
    let mut host = on_map(spec, "course", map);
    for (name, value) in settings {
        host.call("console", &json!({ "command": format!("{name} {value}") }));
        host.call("advance", &json!({ "frames": SENDS }));
    }
    host.call("console", &json!({ "command": "map course" }));
    host.call("advance", &json!({ "frames": JOINED }));
    host
}

// spec BOT-2.40, BOT-4.16, BOT-4.17, BOT-4.18: a walker leaps a gap and comes down on a floor 64 long
// past it, or on one that goes on, 40 up or level, at a gravity of 100 and 50 and with a run of 200.
// So it does over a gap a leap clears at a gravity of 1600, and it has no route across a wider one
// there, in each game
#[test]
fn a_leap_follows_the_games_gravity_and_speed() {
    let cases: [(f32, f32, [f64; 4], &str); 5] = [
        (100.0, 320.0, [80.0, 64.0, 16.0, 0.0], "arrived"),
        (50.0, 320.0, [48.0, 452.0, 256.0, 40.0], "arrived"),
        (100.0, 200.0, [80.0, 420.0, 256.0, 0.0], "arrived"),
        (1600.0, 320.0, [80.0, 64.0, 16.0, 0.0], "arrived"),
        (1600.0, 320.0, [144.0, 64.0, 16.0, 0.0], "no_route"),
    ];
    for spec in COURSES {
        let game = spec.game;
        for (gravity, speed, [gap, long, half, rise], end) in cases {
            let mut map = chasm_from(-512.0, [0.0, 500.0]);
            let far = cuboid([gap, -half, -256.0], [gap + long, half, rise]);
            map.entities[0].items.push(Item::Brush(far));
            let settings = [("sv_gravity", gravity), ("sv_maxspeed", speed)];
            let mut host = on_map_with(spec, &map, &settings);
            let point = json!({ "point": [gap + long / 2.0, 0.0, rise + 24.0] });
            let (ended, origins) = walked(&mut host, &point);
            let lowest = origins
                .iter()
                .map(|(origin, _)| origin[2])
                .fold(f32::INFINITY, f32::min);
            let case = format!("{game:?}, {gravity}, {speed}, {gap} across, {rise} up");
            assert!(lowest > 0.0, "{case}: it fell into the gap: {ended}");
            assert_eq!(ended["end"], end, "{case}: {ended}");
        }
    }
}

// spec BOT-2.45: a train that comes to a corner with a `wait` below 0 stays there as solid as a
// ledge: its deck, a jump above the floor, is jumped onto, not walked into, in each game
#[test]
fn a_walk_jumps_onto_a_train_parked_for_good() {
    for spec in COURSES {
        let game = spec.game;
        let mut map = ledged(1.0);
        let deck = cuboid([0.0, -64.0, 1.0], [128.0, 64.0, 31.0]);
        map.push_entity(entity("func_train", &[("target", "stop")], vec![deck]));
        map.push_entity(entity(
            "path_corner",
            &[
                ("targetname", "stop"),
                ("target", "stop"),
                ("wait", "-1"),
                ("origin", "0 -64 1"),
            ],
            Vec::new(),
        ));
        let mut host = on_map(spec, "parked", &map);
        let (ended, _) = walked(&mut host, &json!({ "point": [64.0, 0.0, 55.0] }));
        assert_eq!(ended["end"], "arrived", "{game:?}: {ended}");
        assert!(host.origin()[2] > 50.0, "{game:?}: {:?}", host.origin());
    }
}
