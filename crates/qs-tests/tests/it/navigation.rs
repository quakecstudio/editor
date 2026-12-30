// SPDX-License-Identifier: GPL-3.0-or-later

//! Moves between the areas of a room (NAV-2, NAV-3), tried in `qs-sim` by a player that the room's
//! own QuakeC plays: a floor from x -512 to 0, and east of it what each test puts there.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap, panic or index is a failed test"
)]

use std::rc::Rc;

use qc_progs::Progs;
use qs_bots::{Mind, Mode, Purpose, View, Weapons};
use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef};
use qs_nav::{
    Areas, Goal, Journey, Level, LevelMap, MovingEntities, Navigator, Player, PredictionResult,
    Reachability, Scene, Step, TravelFlags, TravelState, TravelType,
};
use qs_sim::{Body, ClientId, LoadOptions, QcValue, Skill, UserCmd, World};
use qs_units::{DBounds, DVec3, Vec3};

use crate::shape_stairs::{FRAME, progs_of};

/// A player that jumps as id's `PlayerJump` does: on the ground, with the button let go since; and
/// out of the water as id's `CheckWaterJump` (`client.qc`) has it, before a wall it can see over.
pub(crate) const GAME: &str = "\
void(entity e, vector o) setorigin = #2;
void(entity e, string m) setmodel = #3;
void(entity e, vector min, vector max) setsize = #4;
entity(entity start, .string fld, string match) find = #18;
void(vector v1, vector v2, float nomonsters, entity forent) traceline = #16;
void(vector ang) makevectors = #1;
string(string s) precache_model = #20;
void() main = {};
void() StartFrame = {};
void() PlayerPostThink = {};
void() PutClientInServer;
void() ClientKill = { PutClientInServer(); };
void() ClientConnect = {};
void() ClientDisconnect = {};
void() SetNewParms = {};
void() SetChangeParms = {};
void() worldspawn = { precache_model(\"progs/player.mdl\"); };
void() info_player_start = {};
void() does_nothing = {};
void() func_wall = { self.solid = 4; self.movetype = 7; setmodel(self, self.model); };
.float ltime;
.float rises_for;
.float starts_at;
.float dmg;
.float speed;
.float armortype;
.float armorvalue;
.vector rises;
void() lift_moves;
void() lift_rests = {
    self.velocity = '0 0 0';
    self.think = lift_moves;
    self.nextthink = self.ltime + 2 + self.rises_for;
};
void() lift_moves = {
    if (self.origin_z < self.rises_z * 0.5)
        self.velocity = self.rises;
    else
        self.velocity = '0 0 0' - self.rises;
    self.think = lift_rests;
    self.nextthink = self.ltime + 1;
};
void() door_stops = { self.velocity = '0 0 0'; };
void() door_opens = {
    if (self.velocity_z == 0 && self.origin_z == 0) {
        self.velocity = '0 0 -140';
        self.think = door_stops;
        self.nextthink = self.ltime + 1.5;
    }
};
void() func_late = {
    func_wall();
    self.think = door_opens;
    self.nextthink = self.ltime + 60;
};
void() rises_on = {
    self.touch = does_nothing;
    self.velocity = self.rises;
    self.think = door_stops;
    self.nextthink = self.ltime + 600;
};
void() func_rises = { func_wall(); self.touch = rises_on; };
.float wait;
void() sags = {
    self.velocity = self.rises;
    self.think = door_stops;
    self.nextthink = self.ltime + self.rises_for;
};
void() func_sags = {
    func_wall();
    self.think = sags;
    self.nextthink = self.ltime + self.starts_at;
};
void() func_train = { func_sags(); self.classname = \"train\"; };
void() hops = { setorigin(self, self.rises); };
void() func_hops = { func_wall(); self.think = hops; self.nextthink = self.ltime + self.starts_at; };
void() func_opens = { func_wall(); self.touch = door_opens; };
void() func_lift = { func_wall(); lift_rests(); };
.float has_key;
.float shut_until;
.float cnt;
void() trap_springs;
void() trap_rests = {
    self.velocity = '0 0 0';
    self.think = trap_springs;
    if (self.wait) self.nextthink = self.ltime + self.wait;
};
void() trap_returns = {
    self.velocity = '0 0 0' - self.rises;
    self.think = trap_rests;
    self.nextthink = self.ltime + 1;
};
void() trap_waits = {
    self.velocity = '0 0 0';
    self.think = trap_returns;
    self.nextthink = self.ltime + 1 + self.cnt * 10;
};
void() trap_springs = {
    self.velocity = self.rises;
    self.think = trap_waits;
    self.nextthink = self.ltime + 1;
};
void() func_trap = {
    func_wall();
    self.think = trap_springs;
    self.nextthink = self.ltime + 1;
};
.entity partner;
void() finds_trap = {
    self.partner = find(world, classname, \"func_trap\");
    if (self.cnt == 1) self.owner = self.partner;
    if (self.cnt == 2) self.enemy = self.partner;
    if (self.cnt == 3) self.partner.owner = self;
    if (self.cnt == 4) self.partner.owner = self.partner;
};
void() info_partner = { self.think = finds_trap; self.nextthink = time + 0.5; };
void() brief_shuts = {
    self.velocity = '0 0 140';
    self.think = door_stops;
    self.nextthink = self.ltime + 0.7;
};
.float goes_up;
void() step_sinks = {
    self.velocity = '0 0 -100' * self.goes_up;
    self.think = door_stops;
    self.nextthink = self.ltime + 0.4;
};
void() step_waits = {
    self.velocity = '0 0 0';
    self.think = step_sinks;
    self.nextthink = self.ltime + 0.5 + self.cnt * 5;
    self.cnt = 1;
};
void() opens_door = {
    local entity door;
    door = find(world, targetname, \"door\");
    if (door.classname == \"func_step\") {
        if (door.velocity_z == 0 && door.origin_z < 1 && time > door.shut_until) {
            door.shut_until = time + 3;
            door.velocity = '0 0 100' * door.goes_up;
            door.think = step_waits;
            door.nextthink = door.ltime + 0.4;
        }
        return;
    }
    if (door.origin_z > -1 && time > door.shut_until) {
        door.velocity = '0 0 -140';
        door.think = door_stops;
        door.nextthink = door.ltime + 1.5;
        if (door.classname == \"func_ajar\") door.nextthink = door.ltime + 0.1;
        if (door.classname == \"func_brief\" && !door.has_key) {
            door.has_key = 1;
            door.shut_until = time + 4;
            door.think = brief_shuts;
            door.nextthink = door.ltime + 0.7;
        }
    }
};
void() func_door = { func_wall(); };
void() nears = {
    local entity player;
    player = find(world, classname, \"player\");
    self.velocity = '0 0 0';
    if (player.origin_x > self.absmin_x - 250) {
        if (self.origin_z > -90) self.velocity = '0 0 -200';
    } else if (self.origin_z < 0) self.velocity = '0 0 200';
    self.think = nears;
    self.nextthink = self.ltime + 0.05;
};
void() func_nears = { func_wall(); self.touch = does_nothing; nears(); };
void() goes_away = { self.solid = 0; setorigin(self, self.origin); };
void() monster_guard = {
    self.solid = 3;
    self.health = 100;
    setsize(self, '-16 -128 -24', '16 128 80');
    setorigin(self, self.origin);
    self.think = goes_away;
    self.nextthink = 50;
};
void() steps_in = {
    local entity player;
    player = find(world, classname, \"player\");
    self.solid = 0;
    if (player.origin_z > 30) self.solid = 3;
    setorigin(self, self.origin);
    self.think = steps_in;
    self.nextthink = time + 0.05;
};
void() monster_steps_in = { monster_guard(); steps_in(); };
void() info_steps_in = { monster_steps_in(); self.health = 0; };
void() is_caught = {
    local entity player;
    player = find(world, classname, \"player\");
    if (time > 150)
    if (player.origin_x < self.origin_x + 60)
    if (player.origin_y > self.origin_y - 60) {
        self.health = 0;
        opens_door();
        goes_away();
        return;
    }
    self.think = is_caught;
    self.nextthink = time + 0.1;
};
void() monster_shy = {
    self.solid = 3;
    self.health = 100;
    self.takedamage = 2;
    self.flags = 32;
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, self.origin);
    self.think = is_caught;
    self.nextthink = 1;
};
void() is_tried_ajar = {
    if (self.origin_z > -1)
        return;
    if (time > self.shut_until)
        other.has_key = 1 - other.has_key;
    self.shut_until = time + 1;
};
void() func_ajar = { func_wall(); self.touch = is_tried_ajar; };
void() func_step = { func_wall(); self.goes_up = 1; };
void() func_brief = { func_wall(); };
void() func_block = {
    func_wall();
    self.classname = \"func_step\";
    self.goes_up = -1;
    self.cnt = 0.8;
    self.touch = does_nothing;
};
void() func_pressed = { func_wall(); self.touch = opens_door; };
void() is_in = { self.velocity = '0 0 0'; opens_door(); };
void() goes_in = {
    self.touch = does_nothing;
    self.velocity = '0 0 -10';
    self.think = is_in;
    self.nextthink = self.ltime + 0.5;
};
void() func_slow_button = { func_wall(); self.touch = goes_in; };
void() moves_and_opens = { opens_door(); door_opens(); };
void() func_button = { func_wall(); self.touch = moves_and_opens; };
void() func_rising_button = { func_sags(); self.touch = moves_and_opens; };
void() func_shot = { func_wall(); self.takedamage = 1; self.health = 1; };
void() is_shot_late = { self.takedamage = 1; };
void() func_shot_late = {
    func_wall();
    self.health = 1;
    self.think = is_shot_late;
    self.nextthink = self.ltime + 40;
};
void() shutter_rests = {
    self.velocity = '0 0 0';
    self.takedamage = 1;
};
void() shutter_shuts = {
    self.velocity = '0 0 700';
    self.think = shutter_rests;
    self.nextthink = self.ltime + 0.3;
};
void() shutter_waits = {
    self.velocity = '0 0 0';
    self.think = shutter_shuts;
    self.nextthink = self.ltime + 0.5;
};
void() shutter_opens = {
    self.takedamage = 0;
    self.velocity = '0 0 -700';
    self.think = shutter_waits;
    self.nextthink = self.ltime + 0.3;
};
void() func_shutter = { func_shot(); };
void() trigger_altar = {
    func_shot();
    self.solid = 2;
    self.modelindex = 0;
};
void() is_unlocked = { if (other.has_key) door_opens(); };
void() func_locked = { func_wall(); self.touch = is_unlocked; self.items = 1; };
void() func_dull = { func_wall(); self.touch = does_nothing; };
void() is_taken = {
    if (other.classname != \"player\")
        return;
    other.has_key = 1;
    self.solid = 0;
    self.modelindex = 0;
};
void() item_key = {
    self.solid = 1;
    self.touch = is_taken;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, self.origin);
};
void() is_shared = {
    if (other.classname != \"player\")
        return;
    other.has_key = 1;
    other.items = other.items | 1;
};
void() item_shared = { item_key(); self.touch = is_shared; };
void() falls = { setorigin(self, self.origin + '-900 -200 0'); };
void() item_falls = { item_key(); self.think = falls; self.nextthink = time + 1; };
.float comes_at;
void() item_late = { self.think = item_key; self.nextthink = self.comes_at; };
void() item_dull = { item_key(); self.touch = does_nothing; };
void() kills_once = {
    if (!other.has_key)
        return;
    other.deadflag = 2;
    other.has_key = 0;
    other.items = 0;
    self.solid = 0;
};
void() turns_back = {
    self.velocity = '0 0 0' - self.velocity;
    self.nextthink = time + 1;
};
void() item_flies = {
    item_key();
    self.movetype = 8;
    self.velocity = '0 100 0';
    self.think = turns_back;
    self.nextthink = time + 1;
};
void(void() touches) becomes_trigger = {
    self.solid = 1;
    self.touch = touches;
    setmodel(self, self.model);
    self.modelindex = 0;
};
void() trigger_hurt = { becomes_trigger(kills_once); };
void() is_crossed = { if (other.classname == \"player\") opens_door(); };
void() trigger_once = { becomes_trigger(is_crossed); };
void() leaves = {
    if (other.classname != \"player\")
        return;
    other.solid = 0;
    other.movetype = 0;
};
void() trigger_changelevel = { becomes_trigger(leaves); };
void() leaves_late = { if (time > 8) leaves(); };
void() trigger_late = { becomes_trigger(leaves_late); };
void() sends = {
    local entity to;
    if (other.classname != \"player\")
        return;
    to = find(world, classname, \"info_teleport_destination\");
    setorigin(other, to.origin);
    if (other.flags & 512)
        other.flags = other.flags - 512;
};
void() trigger_teleport = { becomes_trigger(sends); };
void() blows_once = {
    self.touch = does_nothing;
    other.velocity = '300 0 270';
    other.flags = other.flags - (other.flags & 512);
};
void() may_blow = { becomes_trigger(blows_once); };
void() trigger_blow = { self.think = may_blow; self.nextthink = 2; };
void() blows = { if (other.classname == \"player\") other.velocity = '120 0 300'; };
void() trigger_push = { becomes_trigger(blows); };
void() lifts = { if (other.classname == \"player\") other.velocity = '0 0 300'; };
void() stings = { if (!(other.flags & 64)) other.deadflag = 2; };
void() trigger_sting = { becomes_trigger(stings); };
void() trigger_wind = { self.classname = \"trigger_push\"; becomes_trigger(lifts); };
void() slows = {
    if (other.classname == \"player\")
        if (other.velocity_z < -50)
            other.velocity_z = -50;
};
void() trigger_updraft = { becomes_trigger(slows); };
void() shoves = { if (other.classname == \"player\") other.velocity = '-300 0 0'; };
void() trigger_shove = { self.classname = \"trigger_push\"; becomes_trigger(shoves); };
void() info_teleport_destination = {};
void() goes_about = {
    self.cnt = self.cnt + 1;
    if (self.cnt > 120)
        self.cnt = 81;
    self.nextthink = time + 0.5;
    setorigin(self, '-100 60 48');
    if (self.cnt < 80)
        setorigin(self, '200 0 48');
    if (self.cnt == 110)
        setorigin(self, '460 0 48');
};
void() moving_destination = {
    self.classname = \"info_teleport_destination\";
    self.think = goes_about;
    self.nextthink = time + 0.5;
};
void() plat_falls = {
    self.velocity = '0 0 -160';
    self.think = door_stops;
    self.nextthink = self.ltime + 1 + self.rises_for;
};
void() plat_waits = {
    self.velocity = '0 0 0';
    self.think = plat_falls;
    self.nextthink = self.ltime + 3;
};
void() plat_rises = {
    if (self.velocity_z == 0 && self.origin_z < 1) {
        self.velocity = '0 0 160';
        self.think = plat_waits;
        self.nextthink = self.ltime + 1;
    }
};
void() plat_is_back = { self.origin = '0 0 0'; };
void() plat_turns_back = {
    self.velocity = '0 0 0';
    self.think = plat_is_back;
    self.nextthink = self.ltime + 0.1;
};
void() is_at_middle = {
    local entity plat;
    plat = find(world, classname, \"func_slab\");
    if (other.classname == \"player\" && plat.velocity_z == 0 && plat.origin_z < 1) {
        plat.velocity = '0 0 160';
        plat.think = plat_waits;
        plat.nextthink = plat.ltime + 1 + plat.rises_for;
    }
};
void() trigger_middle = { becomes_trigger(is_at_middle); };
void() is_at_held_middle = {
    local entity plat;
    plat = find(world, classname, \"func_slab\");
    if (plat.velocity_z != 0 || plat.origin_z > 1)
        return;
    is_at_middle();
    if (plat.velocity_z != 0 && !other.has_key) {
        plat.think = plat_turns_back;
        plat.nextthink = plat.ltime + 0.09;
    }
};
void() trigger_held_middle = { becomes_trigger(is_at_held_middle); };
void() func_slab = { func_wall(); self.speed = 160; };
void() knocks = {
    if (time < self.shut_until)
        return;
    self.shut_until = time + 0.1;
    other.velocity = '200 0 0';
};
void() func_press = {
    func_wall();
    self.velocity = '0 0 -50';
    self.blocked = knocks;
    self.think = door_stops;
    self.nextthink = self.ltime + 6000;
};
void() ferry_moves;
void() ferry_rests = {
    self.velocity = '0 0 0';
    self.think = ferry_moves;
    self.nextthink = self.ltime + 0.1;
};
void() ferry_moves = {
    if (self.origin_x > 100)
        self.velocity = '-100 0 0';
    else
        self.velocity = '100 0 0';
    self.think = ferry_rests;
    self.nextthink = self.ltime + 2;
};
void() paternoster_moves;
void() paternoster_goes = {
    if (self.velocity_z == 0 && self.origin_z < 1)
        paternoster_moves();
};
void() paternoster_rests = {
    self.velocity = '0 0 0';
    self.solid = 4;
    setorigin(self, self.origin);
    self.cnt = self.cnt + 1;
    if (self.cnt > 2 && self.origin_z < 1 && self.maxs_z > -200) {
        self.touch = paternoster_goes;
        return;
    }
    self.think = paternoster_moves;
    self.nextthink = self.ltime + 2;
};
void() paternoster_moves = {
    if (self.origin_z > 1) {
        self.solid = 0;
        self.velocity = '0 0 -160';
    } else
        self.velocity = '0 0 160';
    self.think = paternoster_rests;
    self.nextthink = self.ltime + self.rises_for;
};
void() func_paternoster = { func_wall(); self.rises_for = (100 - self.maxs_z) / 160; paternoster_rests(); };
void() slides = {
    if (self.cnt || other.origin_x < 60)
        return;
    self.cnt = 1;
    self.velocity = '0 -400 0';
    self.think = door_stops;
    self.nextthink = self.ltime + 1;
};
void() func_slides = { func_wall(); self.touch = slides; };
void() func_sinks = {
    func_wall();
    self.think = door_opens;
    self.nextthink = self.ltime + 1;
};
void() func_ferry = { func_wall(); ferry_rests(); };
void() func_plat = { func_wall(); self.touch = plat_rises; };
void() shoots = {
    other = self;
    makevectors(self.v_angle);
    local float far;
    far = 2048;
    if (self.items & 4096)
        far = 64;
    traceline(self.origin + '0 0 16', self.origin + '0 0 16' + v_forward * far, 0, self);
    if (trace_ent.takedamage && trace_ent.classname != \"monster_shy\") {
        trace_ent.takedamage = 0;
        if (trace_ent.classname == \"func_shutter\") {
            self = trace_ent;
            shutter_opens();
            self = other;
        } else {
            opens_door();
        }
    }
};
float has_axe;
void() info_axe = { has_axe = 1; };
void() misc_crate = {
    self.solid = 2;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-32 -32 0', '32 32 64');
    setorigin(self, self.origin);
};
void() PutClientInServer = {
    local entity spot;
    spot = find(world, classname, \"info_player_start\");
    self.classname = \"player\";
    self.health = 100;
    self.takedamage = 2;
    self.deadflag = 0;
    self.flags = 8 + 4096;
    self.solid = 3;
    self.movetype = 3;
    self.view_ofs = '0 0 22';
    self.items = 4096 * has_axe;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, spot.origin);
};
void() water_jump = {
    local vector start;
    makevectors(self.angles);
    v_forward_z = 0;
    start = self.origin + '0 0 8';
    traceline(start, start + v_forward * 24, 1, self);
    if (trace_fraction == 1)
        return;
    self.movedir = trace_plane_normal * -50;
    start_z = start_z + self.maxs_z - 8;
    traceline(start, start + v_forward * 24, 1, self);
    if (trace_fraction < 1)
        return;
    self.flags = self.flags | 2048;
    self.velocity_z = 225;
    self.teleport_time = time + 2;
};
void() PlayerPreThink = {
    if (self.deadflag) {
        if (self.button0)
            PutClientInServer();
        return;
    }
    if (self.button0)
        shoots();
    if (self.waterlevel == 2)
        water_jump();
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
pub(crate) fn room(east: &[([f64; 2], f64)]) -> Vec<u8> {
    compiled(&room_map(east, None))
}

pub(crate) fn cuboid(min: [f64; 3], max: [f64; 3], texture: &str) -> Brush {
    let surface = Surface {
        texture: texture.as_bytes().to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    };
    let bounds = DBounds::new(DVec3::from_array(min), DVec3::from_array(max));
    Brush::cuboid(bounds, &surface).unwrap()
}

/// The map of [`room`], with a `func_wall` across the room from x 200 to 216 in it, from the south
/// wall to `wall`: the areas, cut from the world alone, have nothing there.
pub(crate) fn room_map(east: &[([f64; 2], f64)], wall: Option<f64>) -> MapFile {
    let mut file = MapFile::parse(
        b"{\n\"classname\" \"worldspawn\"\n}\n\
          {\n\"classname\" \"info_player_start\"\n\"origin\" \"-400 0 32\"\n}\n",
    )
    .unwrap();
    let cuboid = |min, max| cuboid(min, max, "rock");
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
    if let Some(north) = wall {
        let mut entity = Entity::new();
        entity.set(b"classname", b"func_wall").unwrap();
        let across = cuboid([200.0, -128.0, -256.0], [216.0, north, 256.0]);
        entity.items.push(Item::Brush(across));
        file.push_entity(entity);
    }
    file
}

pub(crate) fn compiled(file: &MapFile) -> Vec<u8> {
    let compiled = qs_map_bsp::Compiler::default().compile(&file.to_bytes(), None);
    compiled.unwrap().bsp
}

/// The room's game with its player standing in it, its areas and the moves proposed in it.
fn played(progs: &Progs<'_>, bsp: &[u8]) -> (World, LevelMap, Vec<Reachability>) {
    let bsp = Bsp::read(bsp, BspLoader::default()).unwrap();
    let files = Rc::new(|_: &str| None);
    let mut world = World::load(progs, "room", &bsp, files, LoadOptions::default()).unwrap();
    world.settle(progs).unwrap();
    world.connect(progs).unwrap();
    for _ in 0..36 {
        world.frame(progs, FRAME).unwrap();
        drop(world.take_messages(ClientId::FIRST));
    }
    let nav = LevelMap::of(&bsp).unwrap();
    let moves = nav.areas.reachabilities(&world.motion());
    (world, nav, moves)
}

/// The game with nothing known that moves.
fn scene<'a>(
    areas: &'a Areas,
    things: &'a MovingEntities,
    world: &'a World,
    progs: &'a Progs<'a>,
) -> Scene<'a> {
    Scene {
        areas,
        entities: things,
        world,
        progs,
        id: ClientId::FIRST,
    }
}

pub(crate) fn tried(
    made: &Reachability,
    areas: &Areas,
    world: &World,
    progs: &Progs<'_>,
) -> PredictionResult {
    let things = MovingEntities::default();
    made.predict(&scene(areas, &things, world, progs), ClientId::FIRST)
}

/// The moves of `travel` that go east from the west floor, whose edge a player's middle, 16 from
/// the side of its box, meets a ledge before and leaves a drop after.
pub(crate) fn over(moves: &[Reachability], travel: TravelType) -> Vec<Reachability> {
    let east = |made: &&Reachability| made.start.x() < 17.0 && made.end.x() > made.start.x() + 1.0;
    let of_kind = moves.iter().filter(|made| made.travel_type == travel);
    of_kind.filter(east).copied().collect()
}

// spec NAV-2.1, NAV-2.2, NAV-2.3, NAV-3.2, NAV-3.4, NAV-3.5: a step is walked up, a ledge a jump
// reaches is jumped onto, and a player falls off an edge onto the floor below; each works in the
// game, and none is proposed onto a ledge no jump reaches
#[test]
fn a_step_a_ledge_and_a_drop_are_each_got_over_in_their_way() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (top, travel) in [
        (16.0, TravelType::Walk),
        (40.0, TravelType::BarrierJump),
        (-100.0, TravelType::WalkOffLedge),
    ] {
        let (world, nav, moves) = played(&progs, &room(&[([0.0, 512.0], top)]));
        let found = over(&moves, travel);
        assert!(!found.is_empty(), "{top}: {moves:?}");
        for made in found {
            let trial = tried(&made, &nav.areas, &world, &progs);
            assert!(
                matches!(trial, PredictionResult::Reached(time) if time < 3.0),
                "{top}: {trial:?} {made:?}"
            );
        }
    }
    let (_, _, moves) = played(&progs, &room(&[([0.0, 512.0], 60.0)]));
    let up = moves
        .iter()
        .filter(|made| made.end.z() > 60.0 && made.start.z() < 60.0);
    assert_eq!(up.count(), 0);
}

// spec NAV-2.4, NAV-3.3, NAV-3.4, NAV-3.6: a pit 160 across is leapt from the floor's edge at a
// run, and one 300 across is proposed no leap over
#[test]
fn a_pit_is_leapt_when_a_running_jump_clears_it() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (world, nav, moves) = played(&progs, &room(&[([160.0, 512.0], 0.0)]));
    let leaps = over(&moves, TravelType::Leap);
    let made = leaps
        .iter()
        .filter(|leap| leap.end.z() > 0.0)
        .filter(|leap| {
            matches!(
                tried(leap, &nav.areas, &world, &progs),
                PredictionResult::Reached(_)
            )
        });
    assert!(made.count() > 0, "{leaps:?}");
    let (_, _, moves) = played(&progs, &room(&[([300.0, 512.0], 0.0)]));
    let mut far = over(&moves, TravelType::Leap);
    far.retain(|leap| leap.end.z() > 0.0);
    assert_eq!(far, [], "one into the pit is no way over it");
}

// spec NAV-2.8: a pit that a player leaps at a run from a wide ledge is proposed no leap over from a
// ledge with a wall close behind it, where the player has no room to run
#[test]
fn a_leap_needs_room_to_run() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (edge, far) = (140.0, 340.0);
    for (behind, is_leapt) in [(200.0, false), (0.0, true)] {
        let east = [
            ([40.0, 124.0], behind),
            ([124.0, edge], 0.0),
            ([far, 512.0], 0.0),
        ];
        let (_, _, moves) = played(&progs, &room(&east));
        let is_over = |made: &Reachability| {
            made.travel_type == TravelType::Leap
                && f64::from(made.start.x()) < edge + 16.0
                && f64::from(made.end.x()) > far - 16.0
                && made.end.z() > 0.0
        };
        assert_eq!(moves.iter().any(is_over), is_leapt, "{behind}: {moves:?}");
    }
}

// spec NAV-2.10: a pit is proposed a leap over when a player that jumps a frame early still gets across,
// though not when only one that jumps at the very edge does
#[test]
fn a_leap_leaves_room_for_an_early_jump() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    // A level leap takes 0.675 seconds, 216 units at 320 a second, and a frame less is 211.6. It goes
    // from 16 units past the rim to 16 units in from the far edge.
    for (far, is_leapt) in [(226.0, true), (230.0, false)] {
        let (_, _, moves) = played(&progs, &room(&[([far, 512.0], 0.0)]));
        let mut leaps = over(&moves, TravelType::Leap);
        leaps.retain(|leap| leap.end.z() > 0.0);
        assert_eq!(!leaps.is_empty(), is_leapt, "{far}: {leaps:?}");
    }
}

// spec NAV-2.9: a leap into deep water ends where the player begins to swim, not on the floor under
// the water, and none is proposed into slime or lava
#[test]
fn a_leap_ends_where_it_enters_water() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (liquid, is_leapt) in [("*water1", true), ("*slime0", false), ("*lava1", false)] {
        let mut map = room_map(&[([400.0, 512.0], 0.0)], None);
        let pool = cuboid([0.0, -128.0, -256.0], [400.0, 128.0, -64.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        let (world, nav, moves) = played(&progs, &compiled(&map));
        let mut leaps = over(&moves, TravelType::Leap);
        leaps.retain(|leap| leap.start.z() > 0.0 && leap.end.z() < 0.0);
        assert_eq!(!leaps.is_empty(), is_leapt, "{liquid}: {leaps:?}");
        for leap in leaps {
            assert!(leap.end.z() > -128.0, "at the top of the water: {leap:?}");
            let trial = tried(&leap, &nav.areas, &world, &progs);
            assert!(
                matches!(trial, PredictionResult::Reached(_)),
                "{trial:?} {leap:?}"
            );
        }
    }
}

// spec NAV-2.7: a step down is no drop to leap over, unless lava stands on it
#[test]
fn shallow_lava_is_leapt_over() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (liquid, is_leapt) in [
        (None, false),
        (Some("*water1"), false),
        (Some("*lava1"), true),
    ] {
        let mut map = room_map(&[([0.0, 160.0], -16.0), ([160.0, 512.0], 0.0)], None);
        if let Some(liquid) = liquid {
            let pool = cuboid([0.0, -128.0, -16.0], [160.0, 128.0, -2.0], liquid);
            map.entities[0].items.push(Item::Brush(pool));
        }
        let (world, nav, moves) = played(&progs, &compiled(&map));
        let mut leaps = over(&moves, TravelType::Leap);
        leaps.retain(|leap| leap.end.z() > 16.0);
        let made = leaps.iter().any(|leap| {
            matches!(
                tried(leap, &nav.areas, &world, &progs),
                PredictionResult::Reached(_)
            )
        });
        assert_eq!(made, is_leapt, "{liquid:?}: {leaps:?}");
    }
}

// spec NAV-3.13: a player can run through a shallow pool from one floor to another, but a trial of that
// fails in slime and in lava, unless the move goes there
#[test]
fn a_trial_ends_in_slime_and_lava() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (liquid, runs_through) in [("*water1", true), ("*slime0", false), ("*lava1", false)] {
        let mut map = room_map(&[([0.0, 160.0], -16.0), ([160.0, 512.0], 0.0)], None);
        let pool = cuboid([0.0, -128.0, -16.0], [160.0, 128.0, -2.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        let (world, nav, moves) = played(&progs, &compiled(&map));
        let is_reached = |made: &Reachability| {
            matches!(
                tried(made, &nav.areas, &world, &progs),
                PredictionResult::Reached(_)
            )
        };
        let into = *over(&moves, TravelType::Walk).first().unwrap();
        let place_at = |x| {
            nav.areas
                .place_at(Vec3::new(x, into.start.y(), 24.0))
                .unwrap()
        };
        let across = Reachability {
            from: place_at(-100.0),
            to: place_at(300.0),
            end: Vec3::new(300.0, into.start.y(), 24.0),
            ..into
        };
        assert!(is_reached(&into), "{liquid}");
        assert_eq!(is_reached(&across), runs_through, "{liquid}");
    }
}

/// A brush that rises from the floor at `x` to 200 above it, 200 further east.
fn slope(x: i32) -> Brush {
    let (end, side) = (x.saturating_add(200), "rock 0 0 0 1 1");
    let text = format!(
        "{{\n\"classname\" \"worldspawn\"\n{{\n\
         ( {x} 0 0 ) ( {end} 64 200 ) ( {end} 0 200 ) {side}\n\
         ( {end} 0 0 ) ( {end} 0 64 ) ( {end} 64 0 ) {side}\n\
         ( {x} 0 -64 ) ( {end} 0 -64 ) ( {x} 64 -64 ) {side}\n\
         ( {x} 0 0 ) ( {x} 64 0 ) ( {x} 0 64 ) {side}\n\
         ( 0 -128 0 ) ( 0 -128 64 ) ( 64 -128 0 ) {side}\n\
         ( 0 128 0 ) ( 64 128 0 ) ( 0 128 64 ) {side}\n}}\n}}\n"
    );
    let map = MapFile::parse(text.as_bytes()).unwrap();
    let mut items = map.entities[0].items.iter();
    let brush = items.find_map(|item| match item {
        Item::Brush(brush) => Some(brush.clone()),
        _ => None,
    });
    brush.unwrap()
}

// spec NAV-3.14: a leap to the foot of a steep slope over lava is not made, because the player is
// thrown back into the lava as it comes down. One that comes down further up is made
#[test]
fn a_leap_that_is_thrown_back_into_lava_is_not_made() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], -40.0)], None);
    let pool = cuboid([0.0, -128.0, -40.0], [512.0, 128.0, -20.0], "*lava1");
    let brushes = [pool, slope(120)].map(Item::Brush);
    map.entities[0].items.extend(brushes);
    let (world, nav, moves) = played(&progs, &compiled(&map));
    let leaps = over(&moves, TravelType::Leap);
    let leap = leaps.first().unwrap();
    let on_slope = |x: f32| {
        let over = Vec3::new(x, leap.start.y(), 200.0);
        over.with_z(nav.areas.floor_under(over, 400.0).unwrap() + 0.05)
    };
    for (x, is_made) in [(105.0, false), (125.0, true)] {
        let end = on_slope(x);
        let leap = Reachability {
            to: nav.areas.place_at(end).unwrap(),
            end,
            ..*leap
        };
        let trial = tried(&leap, &nav.areas, &world, &progs);
        assert_eq!(
            matches!(trial, PredictionResult::Reached(_)),
            is_made,
            "{x}: {trial:?}"
        );
    }
}

// spec NAV-3.6: a trial leaves the game it was copied from as it was, and says where the player
// ended when it does not make the move, as a walk over a pit
#[test]
fn a_trial_changes_nothing_and_says_where_the_player_ended() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (world, nav, moves) = played(&progs, &room(&[([160.0, 512.0], 0.0)]));
    let before = Player::of(&world, &progs, ClientId::FIRST).unwrap();
    let leaps = over(&moves, TravelType::Leap);
    let leap = *leaps.iter().find(|leap| leap.end.z() > 0.0).unwrap();
    let walk = Reachability {
        travel_type: TravelType::Walk,
        ..leap
    };
    let trial = tried(&walk, &nav.areas, &world, &progs);
    let PredictionResult::EndedAt(ended) = trial else {
        panic!("{trial:?}");
    };
    assert!(ended.z() < -200.0, "at the pit's bottom: {ended:?}");
    assert_eq!(Player::of(&world, &progs, ClientId::FIRST), Some(before));
}

// spec NAV-3.6: a player that hops at a ledge too high for it gives up in a few seconds, before the
// level ends where it stands
#[test]
fn a_trial_of_a_jump_too_high_is_soon_over() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 100.0)], None);
    put(
        &mut map,
        b"trigger_late",
        [-200.0, -128.0, 0.0],
        [0.0, 128.0, 90.0],
    );
    let (world, nav, moves) = played(&progs, &compiled(&map));
    let [start, end] = [[-20.0, 0.0, 24.0], [20.0, 0.0, 124.0]].map(Vec3::from_array);
    let jump = Reachability {
        from: nav.areas.place_at(start).unwrap(),
        to: nav.areas.place_at(end).unwrap(),
        travel_type: TravelType::BarrierJump,
        start,
        end,
        ..moves[0]
    };
    let outcome = tried(&jump, &nav.areas, &world, &progs);
    assert!(
        matches!(outcome, PredictionResult::EndedAt(_)),
        "{outcome:?}"
    );
}

// spec NAV-3.6: a trial lasts until a player that a wind lets down slowly has landed
#[test]
fn a_trial_of_a_slow_fall_goes_on_to_the_floor() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[], None);
    put(
        &mut map,
        b"trigger_updraft",
        [0.0, -128.0, -256.0],
        [512.0, 128.0, 0.0],
    );
    let (world, nav, moves) = played(&progs, &compiled(&map));
    let falls = |made: &&Reachability| {
        made.travel_type == TravelType::WalkOffLedge && made.end.z() < -200.0
    };
    let fall = moves.iter().find(falls).unwrap();
    let outcome = tried(fall, &nav.areas, &world, &progs);
    assert!(
        matches!(outcome, PredictionResult::Reached(time) if time > 4.0),
        "{outcome:?}"
    );
}

// spec NAV-3.6: a move whose start is in something solid is not tried, as the game puts the player
// back where it was before
#[test]
fn a_move_that_starts_in_solid_is_not_tried() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (world, nav, moves) = played(&progs, &room(&[([0.0, 512.0], 16.0)]));
    let step = over(&moves, TravelType::Walk)[0];
    let buried = Reachability {
        start: step.end.with_z(step.end.z() - 24.0),
        ..step
    };
    let trial = tried(&buried, &nav.areas, &world, &progs);
    assert_eq!(trial, PredictionResult::NotPlaced);
}

// spec NAV-3.1, NAV-3.2: the routine that tried a move makes it for the player in the game, from
// where that stands
#[test]
fn a_move_is_made_in_the_game_as_it_was_tried() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (mut world, nav, moves) = played(&progs, &room(&[([0.0, 512.0], 40.0)]));
    let jump = over(&moves, TravelType::BarrierJump)[0];
    let mut attempt = TravelState::new(jump);
    assert_eq!(attempt.planned(), &jump);
    let things = MovingEntities::default();
    let made = (0..400).any(|_| {
        let me = Player::of(&world, &progs, ClientId::FIRST).unwrap();
        let command = attempt.command(&scene(&nav.areas, &things, &world, &progs), &me);
        world.set_command(ClientId::FIRST, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(ClientId::FIRST));
        let me = Player::of(&world, &progs, ClientId::FIRST).unwrap();
        attempt.is_made(&scene(&nav.areas, &things, &world, &progs), &me)
    });
    assert!(made, "{:?}", Player::of(&world, &progs, ClientId::FIRST));
}

/// How many frames in a row a player with no way waits for one: as long as the room's lift takes to
/// come back, and less than the six seconds that a move that failed is kept out for.
const LOST: u16 = 390;

/// Plays `frames` of the game of `bsp`, its player on its way to `to`, and says how that ended with
/// where the player is; `None` when it was still on its way.
fn travelled(progs: &Progs<'_>, bsp: &[u8], to: Vec3, frames: u16) -> (Option<Step>, Vec3) {
    let (mut world, nav, moves) = played(progs, bsp);
    let mut journey = Journey::new(moves.into());
    let at = |world: &World| Player::of(world, progs, ClientId::FIRST).unwrap().position;
    let mut lost = 0_u16;
    for _ in 0..frames {
        let command = match journey.step(
            Level {
                map: &nav,
                world: &world,
                progs,
                id: ClientId::FIRST,
            },
            to,
        ) {
            Step::Move(command) => {
                lost = 0;
                command
            }
            Step::NoRoute if lost < LOST => {
                lost = lost.saturating_add(1);
                UserCmd::default()
            }
            end => return (Some(end), at(&world)),
        };
        world.set_command(ClientId::FIRST, command);
        world.frame(progs, FRAME).unwrap();
        drop(world.take_messages(ClientId::FIRST));
    }
    (None, at(&world))
}

// spec NAV-3.7, NAV-4.1, NAV-4.21: a player goes up a step, over a pit by a running jump and up a
// ledge to the far end of the room, each move tried from where it is and then made
#[test]
fn a_player_travels_over_a_step_a_pit_and_a_ledge() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let east = room(&[
        ([0.0, 128.0], 16.0),
        ([260.0, 384.0], 16.0),
        ([384.0, 512.0], 56.0),
    ]);
    let to = Vec3::new(450.0, 60.0, 56.0 + 24.0);
    let (end, at) = travelled(&progs, &east, to, 1440);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
    assert!((at - to).length() < 30.0, "{at:?}");
}

// spec NAV-4.3: with a pit no jump clears before the place it goes to, the player finds no way,
// having tried what there is, and stays out of the pit
#[test]
fn a_player_with_no_way_says_so() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let east = room(&[([330.0, 512.0], 0.0)]);
    let (end, at) = travelled(&progs, &east, Vec3::new(450.0, 0.0, 24.0), 1440);
    assert_eq!(end, Some(Step::NoRoute));
    assert!(at.z() > 20.0 && at.x() < 0.0, "{at:?}");
}

// spec NAV-1.8, NAV-2.6, NAV-3.8: a player falls into a pool across the room, swims it and climbs
// out over its far rim, 16 over the water
#[test]
fn a_player_swims_a_pool_and_climbs_out() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([256.0, 512.0], 0.0)], None);
    add_pool(&mut map, 256.0);
    let to = Vec3::new(450.0, 40.0, 24.0);
    let bsp = compiled(&map);
    let (end, at) = travelled(&progs, &bsp, to, 1440);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
    let level = Areas::of(&Bsp::read(&bsp, BspLoader::default()).unwrap()).unwrap();
    let count = level.waters().len();
    assert!(count > 60 && count < 250, "one in each cube of 48: {count}");
    let deep = Vec3::new(120.0, 0.0, -100.0);
    let place = level.place_at(deep);
    assert!(place.is_some_and(|place| place.index() >= level.floors().len()));
}

/// Fills the pit of `map` from x 0 to `to` with water, 16 under the floor.
fn add_pool(map: &mut MapFile, to: f64) {
    let pool = cuboid([0.0, -128.0, -256.0], [to, 128.0, -16.0], "*water1");
    let mut group = Entity::new();
    group.set(b"classname", b"func_group").unwrap();
    group.items.push(Item::Brush(pool));
    map.push_entity(group);
}

// spec NAV-1.8: a pool that a wall parts but for a passage 64 high at its bottom, where no straight
// way goes from the middle of the water before it into it, is swum through, as e2m5's sewer
#[test]
fn a_low_passage_under_water_is_swum_through() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([400.0, 512.0], 0.0)], None);
    let wall = cuboid([200.0, -128.0, -192.0], [312.0, 128.0, 256.0], "rock");
    map.entities[0].items.push(Item::Brush(wall));
    add_pool(&mut map, 400.0);
    let to = Vec3::new(450.0, 40.0, 24.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 2160);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

/// A room with a step at x 216, whose way there `wall` stands in.
fn walled(wall: f64) -> Vec<u8> {
    let east = [([0.0, 216.0], 0.0), ([216.0, 512.0], 16.0)];
    compiled(&room_map(&east, Some(wall)))
}

// spec NAV-4.1, NAV-4.3: a wall that the areas do not show stops the trial of the step past it, so
// the player does not go to make it; it keeps the step out of its routes and soon says that it has
// no way
#[test]
fn a_wall_the_areas_do_not_show_is_found_by_trying() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (end, at) = travelled(&progs, &walled(128.0), Vec3::new(400.0, 0.0, 40.0), 720);
    assert_eq!(end, Some(Step::NoRoute), "{at:?}");
    assert!(at.x() < -380.0, "it did not set out for the wall: {at:?}");
}

// spec NAV-4.1: in the air a player waits to land, and then goes on its way
#[test]
fn a_player_in_the_air_waits_to_land() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (mut world, nav, moves) = played(&progs, &room(&[([0.0, 512.0], 16.0)]));
    let up = QcValue::Vector([-400.0, 0.0, 120.0]);
    let id = ClientId::FIRST;
    world
        .set_field_value(&progs, id.edict(), "origin", &up)
        .unwrap();
    world.set_command(id, UserCmd::default());
    world.frame(&progs, FRAME).unwrap();
    let mut journey = Journey::new(moves.into());
    let to = Vec3::new(400.0, 0.0, 40.0);
    let step = journey.step(
        Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        },
        to,
    );
    assert_eq!(step, Step::Move(UserCmd::default()));
}

/// The room with a floor 160 up from x 128 on, and a lift before it as wide as the room that goes
/// up to it in a second and down again, two seconds at each.
fn lift_room() -> Vec<u8> {
    let mut map = room_map(&[([0.0, 128.0], -16.0), ([128.0, 512.0], 160.0)], None);
    let mut lift = Entity::new();
    lift.set(b"classname", b"func_lift").unwrap();
    lift.set(b"rises", b"0 0 160").unwrap();
    let plate = cuboid([2.0, -126.0, -16.0], [126.0, 126.0, 0.0], "rock");
    lift.items.push(Item::Brush(plate));
    map.push_entity(lift);
    compiled(&map)
}

// spec NAV-5.1, NAV-5.2, NAV-5.3, NAV-5.4, NAV-5.5: a player that has seen a lift rest at the foot
// of a floor no jump reaches and at its top goes on to it, rides it and gets off
#[test]
fn a_player_rides_a_lift_it_has_seen_go_up_and_down() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let to = Vec3::new(400.0, 40.0, 184.0);
    let (end, at) = travelled(&progs, &lift_room(), to, 2160);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

// spec NAV-5.4: a player crosses from a lift to a second one that was away when the first was seen
// at its top, as was the first when the second was seen
#[test]
fn an_explorer_crosses_between_things_that_meet_later() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    // A player that falls between the two comes back over the first.
    let floors = [
        ([0.0, 128.0], -16.0),
        ([128.0, 384.0], 60.0),
        ([384.0, 512.0], 160.0),
    ];
    let mut map = room_map(&floors, None);
    for (from, to, top, rises, things) in [
        (2.0, 126.0, 0.0, b"0 0 160".as_slice(), b"4".as_slice()),
        (130.0, 382.0, 160.0, b"0 0 80", b"4.5"),
    ] {
        put(
            &mut map,
            b"func_lift",
            [from, -126.0, top - 16.0],
            [to, 126.0, top],
        );
        let lift = map.entities.last_mut().unwrap();
        lift.set(b"rises", rises).unwrap();
        lift.set(b"rises_for", things).unwrap();
    }
    put(
        &mut map,
        b"trigger_changelevel",
        [440.0, -120.0, 160.0],
        [510.0, 120.0, 220.0],
    );
    let explored = explored(&progs, &map, 14400, Goal::Exit);
    assert!(explored.left, "{}", explored.frame);
}

/// A room with a block that goes up and down between a player and what it is there for.
#[derive(Clone, Copy, Debug)]
struct UnderBlock {
    floors: &'static [([f64; 2], f64)],
    /// The block's `dmg`.
    damage: f32,
    /// The block's `speed`, by which the player judges it. 0 is none.
    speed: f32,
    /// How high the block's bottom is at its lower rest.
    bottom: f64,
    armor_share: f32,
    armor: f32,
    goal: Goal,
    /// Where a key lies, if there is one.
    key: Option<&'static [u8]>,
    /// How far east the block begins, which is 100 units long.
    east: f64,
    /// The block comes down only once, and not again and again.
    trap: Option<Trap>,
}

/// The keys of an entity, with their values.
type Keys = &'static [(&'static [u8], &'static [u8])];

/// What makes a block a trap that springs once.
#[derive(Clone, Copy, Debug)]
struct Trap {
    /// The keys of the block.
    trap: Keys,
    /// The keys of another thing in the level.
    partner: Keys,
}

impl Default for UnderBlock {
    fn default() -> Self {
        Self {
            floors: &[([0.0, 512.0], 0.0)],
            damage: 100.0,
            speed: 0.0,
            bottom: 17.0,
            armor_share: 0.0,
            armor: 0.0,
            goal: Goal::Place(Vec3::new(400.0, 0.0, 40.0)),
            key: None,
            east: 0.0,
            trap: None,
        }
    }
}

impl UnderBlock {
    /// Whether the player goes under the block within 15 seconds.
    fn is_gone_under(self) -> bool {
        let edge = self.east - 16.0;
        self.path().iter().any(|at| f64::from(at.x()) > edge)
    }

    /// Where the player, which has 100 health, is in each frame of those 15 seconds.
    fn path(self) -> Vec<Vec3> {
        let progs_bytes = progs_of(GAME);
        let progs = Progs::read(&progs_bytes).unwrap();
        let id = ClientId::FIRST;
        let mut map = room_map(self.floors, None);
        // A trap falls from where a lift is at its top.
        let (class, bottom, rises) = match self.trap {
            Some(_) => (b"func_trap", self.bottom + 129.0, b"0 0 -129".as_slice()),
            None => (b"func_lift", self.bottom, b"0 0 129".as_slice()),
        };
        let (min, max) = (
            [self.east, -128.0, bottom],
            [self.east + 100.0, 128.0, bottom + 104.0],
        );
        put(&mut map, class, min, max);
        let block = map.entities.last_mut().unwrap();
        block.set(b"rises", rises).unwrap();
        block.set(b"rises_for", b"4").unwrap();
        if let Some(Trap { trap, partner }) = self.trap {
            for (key, value) in trap {
                block.set(key, value).unwrap();
            }
            let mut other = Entity::new();
            other.set(b"classname", b"info_partner").unwrap();
            for (key, value) in partner {
                other.set(key, value).unwrap();
            }
            map.push_entity(other);
        }
        if let Some(origin) = self.key {
            let mut key = Entity::new();
            key.set(b"classname", b"item_key").unwrap();
            key.set(b"origin", origin).unwrap();
            map.push_entity(key);
        }
        let (mut world, nav, _) = played(&progs, &compiled(&map));
        let bodies = world.bodies(&progs);
        let block = bodies.iter().find(|body| body.classname == class);
        let block = block.unwrap().number;
        for (edict, field, value) in [
            (block, "dmg", self.damage),
            (block, "speed", self.speed),
            (id.edict(), "armortype", self.armor_share),
            (id.edict(), "armorvalue", self.armor),
        ] {
            let value = QcValue::Float(value);
            world.set_field_value(&progs, edict, field, &value).unwrap();
        }
        let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
        let walk = (0..1800).map(|frame| {
            let level = Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            };
            let at = Player::of(&world, &progs, id).unwrap().position;
            // It sees the block come down and go up before it sets out.
            let command = if frame < 720 {
                navigator.look(level);
                UserCmd::default()
            } else {
                match navigator.step(level, self.goal) {
                    Step::Move(command) => command,
                    Step::Arrived | Step::NoRoute => navigator.stop(level).unwrap_or_default(),
                }
            };
            world.set_command(id, command);
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
            at
        });
        walk.collect()
    }
}

// spec NAV-4.16: a player does not go under a block that it has seen come down when a blow of the block
// would kill it, and does when it would live, for its health or for its armour. The block is in the
// middle of a floor, before the start of a move or at the end of one, and the player is to go to a
// point, to take a key or to see the floor.
#[test]
fn a_player_keeps_out_from_under_a_block_that_would_kill_it() {
    let deadly = UnderBlock::default();
    let ways = [
        deadly,
        UnderBlock {
            floors: &[([0.0, 132.0], 0.0), ([132.0, 512.0], 16.0)],
            ..deadly
        },
        UnderBlock {
            floors: &[([0.0, 512.0], 16.0)],
            ..deadly
        },
        UnderBlock {
            goal: Goal::Explore,
            key: Some(b"480 0 32"),
            ..deadly
        },
        UnderBlock {
            goal: Goal::ExploreEverything,
            ..deadly
        },
        // The goal is up a step before the block, and the player slides on past it.
        UnderBlock {
            floors: &[([0.0, 60.0], 0.0), ([60.0, 512.0], 16.0)],
            goal: Goal::Place(Vec3::new(44.0, 0.0, 40.0)),
            east: 68.0,
            ..deadly
        },
        UnderBlock {
            floors: &[([0.0, 60.0], 0.0), ([60.0, 512.0], 16.0)],
            goal: Goal::Place(Vec3::new(70.0, 0.0, 40.0)),
            east: 93.0,
            ..deadly
        },
    ];
    for way in ways {
        assert!(!way.is_gone_under(), "{way:?}");
        let harmless = UnderBlock {
            damage: 99.0,
            ..way
        };
        assert!(harmless.is_gone_under(), "{harmless:?}");
    }
    for (damage, armor, expected) in [
        (100.0, 1.0, true),
        (130.0, 200.0, true),
        (143.0, 200.0, false),
    ] {
        let armored = UnderBlock {
            damage,
            armor_share: 0.3,
            armor,
            ..deadly
        };
        assert_eq!(armored.is_gone_under(), expected, "{armored:?}");
    }
}

// spec NAV-4.16: a player goes under a block that would kill it when the block is so slow that the
// player gets out of its way in time, and over one that comes up from below
#[test]
fn a_player_goes_under_a_block_that_it_can_get_away_from() {
    let fast = UnderBlock {
        speed: 200.0,
        ..UnderBlock::default()
    };
    let slow = UnderBlock {
        speed: 50.0,
        ..fast
    };
    // Time enough to get out from under its edge, and not from its middle.
    let neither = UnderBlock {
        speed: 130.0,
        ..fast
    };
    let from_below = UnderBlock {
        bottom: -120.0,
        ..fast
    };
    for (block, expected) in [
        (fast, false),
        (neither, false),
        (slow, true),
        (from_below, true),
    ] {
        assert_eq!(block.is_gone_under(), expected, "{block:?}");
    }
}

// spec NAV-4.16: a player whose goal lies behind such a block looks for what may open another way
#[test]
fn a_player_kept_out_by_a_block_tries_what_else_there_is() {
    let kept_out = UnderBlock {
        key: Some(b"-480 0 32"),
        ..UnderBlock::default()
    };
    let path = kept_out.path();
    assert!(path.iter().any(|at| at.x() < -440.0));
}

// spec NAV-4.23: a player goes under a block that would have killed it once nothing is left to set the
// block off, and keeps out while something may
#[test]
fn a_player_goes_through_the_way_of_a_trap_that_is_spent() {
    let trap: Keys = &[(b"targetname", b"trap")];
    let cases: [(Keys, Keys, bool); 11] = [
        (trap, &[], true),
        (trap, &[(b"target", b"other")], true),
        // The block is its own owner, as a door of id's is.
        (trap, &[(b"cnt", b"4")], true),
        (trap, &[(b"target", b"trap")], false),
        // The other thing has the block as its owner, then as its enemy, and then owns the block.
        (trap, &[(b"cnt", b"1")], false),
        (trap, &[(b"cnt", b"2")], false),
        (trap, &[(b"cnt", b"3")], false),
        (&[], &[], false),
        (&[(b"targetname", b"trap"), (b"health", b"5")], &[], false),
        (&[(b"targetname", b"trap"), (b"items", b"1")], &[], false),
        (&[(b"targetname", b"trap"), (b"wait", b"600")], &[], false),
    ];
    for (trap, partner, expected) in cases {
        let block = UnderBlock {
            trap: Some(Trap { trap, partner }),
            ..UnderBlock::default()
        };
        assert_eq!(block.is_gone_under(), expected, "{trap:?} {partner:?}");
    }
}

/// A block that sets off over the middle of a room without the player having seen it move. The east
/// half of the room is a step up.
#[derive(Clone, Copy, Debug)]
struct SaggingBlock {
    class: &'static [u8],
    /// How low a leg goes that hangs from the block's north side, if it has one.
    leg: Option<f64>,
    damage: &'static [u8],
    /// The block's `wait`. One below 0 has it go on against what is in its way.
    wait: &'static [u8],
    /// How far west and east it goes.
    west: f64,
    east: f64,
    /// How high its bottom is at first, and its velocity.
    bottom: f64,
    way: &'static [u8],
    /// When it sets off, in seconds.
    starts_at: &'static [u8],
    /// How long it moves, in seconds.
    lasts: &'static [u8],
    goal: Goal,
}

impl Default for SaggingBlock {
    fn default() -> Self {
        Self {
            class: b"func_sags",
            damage: b"100",
            wait: b"3",
            leg: None,
            west: -100.0,
            east: 150.0,
            bottom: 90.0,
            way: b"0 0 -2",
            starts_at: b"0.6",
            lasts: b"40",
            goal: Goal::Place(Vec3::new(400.0, 0.0, 40.0)),
        }
    }
}

impl SaggingBlock {
    /// How far east the player, which starts at -400, is in each frame of its first 40 seconds. The way out is at 480.
    fn path(self) -> Vec<f32> {
        let progs_bytes = progs_of(GAME);
        let progs = Progs::read(&progs_bytes).unwrap();
        let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
        let (min, max) = (
            [self.west, -128.0, self.bottom],
            [self.east, 128.0, self.bottom + 50.0],
        );
        let exit = b"trigger_changelevel";
        put(&mut map, exit, [480.0, -120.0, 16.0], [510.0, 120.0, 116.0]);
        put(&mut map, self.class, min, max);
        let block = map.entities.last_mut().unwrap();
        if let Some(low) = self.leg {
            let (min, max) = ([self.west, 100.0, low], [self.east, 128.0, self.bottom]);
            block.items.push(Item::Brush(cuboid(min, max, "rock")));
        }
        for (name, value) in [
            (b"dmg".as_slice(), self.damage),
            (b"wait", self.wait),
            (b"rises", self.way),
            (b"starts_at", self.starts_at),
            (b"rises_for", self.lasts),
        ] {
            block.set(name, value).unwrap();
        }
        let path = explored(&progs, &map, 2880, self.goal).path;
        path.iter().map(|at| at.x()).collect()
    }
}

// spec NAV-4.19: a player keeps out of the way of a block that comes down, though it has not seen the
// block move before, when the block would kill it by one blow or never turns back
#[test]
fn a_player_keeps_out_from_under_a_block_that_comes_down() {
    let deadly = SaggingBlock::default();
    let squashes = SaggingBlock {
        damage: b"2",
        wait: b"-1",
        ..deadly
    };
    let turns_back = SaggingBlock {
        wait: b"3",
        ..squashes
    };
    let train = SaggingBlock {
        class: b"func_train",
        ..turns_back
    };
    let harmless = SaggingBlock {
        damage: b"0",
        ..squashes
    };
    let rises = SaggingBlock {
        bottom: -60.0,
        way: b"0 0 2",
        ..deadly
    };
    let under = SaggingBlock {
        goal: Goal::Place(Vec3::new(-60.0, 0.0, 24.0)),
        ..deadly
    };
    let before_exit = SaggingBlock {
        goal: Goal::Exit,
        ..deadly
    };
    // The step up is a move that begins before the block and ends under it.
    let over_step = SaggingBlock {
        west: 20.0,
        ..before_exit
    };
    for (block, goes_under) in [
        (deadly, false),
        (under, false),
        (before_exit, false),
        (over_step, false),
        (squashes, false),
        (turns_back, true),
        (train, false),
        (harmless, true),
        (rises, true),
    ] {
        let edge = block.west - 16.0;
        let is_under = block.path().iter().any(|&east| f64::from(east) > edge);
        assert_eq!(is_under, goes_under, "{block:?}");
    }
}

// spec NAV-4.19: a player that is under such a block when it sets off goes to the nearest place out of
// its way
#[test]
fn a_player_gets_out_from_under_a_block_that_comes_down() {
    let block = SaggingBlock {
        starts_at: b"3",
        goal: Goal::Place(Vec3::new(-60.0, 0.0, 24.0)),
        ..SaggingBlock::default()
    };
    let path = block.path();
    assert!(
        path.iter().any(|&east| east > -90.0),
        "it is under the block"
    );
    assert!(path.last().is_some_and(|&east| east < -110.0), "{path:?}");
}

// spec NAV-4.30: a player that a slow block comes down on goes on with what it does while there is time
// to leave, and then goes out from under the block
#[test]
fn a_player_under_a_slow_block_goes_on_until_it_has_to_leave() {
    let block = SaggingBlock {
        west: -250.0,
        starts_at: b"1.9",
        goal: Goal::Place(Vec3::new(-30.0, 0.0, 24.0)),
        ..SaggingBlock::default()
    };
    let path = block.path();
    // The block sets off in the second second and takes 17 more to come down to the player.
    assert!(path.get(600).is_some_and(|&east| east > -60.0), "{path:?}");
    assert!(
        path.last()
            .is_some_and(|&east| !(-260.0..160.0).contains(&east)),
        "{path:?}"
    );
}

// spec NAV-4.19: a player under an arch that comes down goes out to a side that is open, though the arch
// has a leg that reaches as low as the player
#[test]
fn a_player_gets_out_from_under_an_arch_that_comes_down() {
    let arch = SaggingBlock {
        leg: Some(10.0),
        starts_at: b"3",
        goal: Goal::Place(Vec3::new(-60.0, 0.0, 24.0)),
        ..SaggingBlock::default()
    };
    let path = arch.path();
    assert!(
        path.iter().any(|&east| east > -90.0),
        "it is under the arch"
    );
    assert!(path.last().is_some_and(|&east| east < -110.0), "{path:?}");
}

// spec NAV-4.19: a player that has nearly run through under a block when it sets off runs on, though the
// near side is no further than the far one
#[test]
fn a_player_runs_on_out_from_under_a_block_that_comes_down() {
    let block = SaggingBlock {
        west: -300.0,
        east: -50.0,
        starts_at: b"1.14",
        ..SaggingBlock::default()
    };
    let path = block.path();
    let is_past = path.iter().take(100).any(|&east| east > -34.0);
    assert!(is_past, "{path:?}");
}

// spec NAV-4.19: a player that a wall comes at does not run into the wall, though the only place out of
// its way is behind it
#[test]
fn a_player_does_not_run_into_a_wall_that_comes_at_it() {
    let wall = SaggingBlock {
        west: -250.0,
        east: -242.0,
        bottom: 1.0,
        way: b"-60 0 0",
        starts_at: b"1.5",
        lasts: b"5",
        ..SaggingBlock::default()
    };
    let path = wall.path();
    assert!(path.iter().all(|&east| east < -350.0), "{path:?}");
}

// spec NAV-4.19: a player that comes to the way out while a door that never turns back still slides out
// of the way waits for the door, and does not leave the way out for the rest of the level
#[test]
fn a_player_waits_before_the_way_out_for_a_door_that_slides_away() {
    let door = SaggingBlock {
        class: b"func_sags",
        leg: None,
        damage: b"2",
        wait: b"-1",
        west: 464.0,
        east: 478.0,
        bottom: 17.0,
        way: b"0 80 0",
        starts_at: b"0.9",
        lasts: b"4",
        goal: Goal::Exit,
    };
    let path = door.path();
    assert!(path.last().is_some_and(|&east| east > 460.0), "{path:?}");
}

// spec NAV-6.37: a player that explores does not say that it has no way on while the only way is before a
// door that never turns back and still slides out of the way. It goes through once the door lets it by.
#[test]
fn an_explorer_waits_for_a_crusher_that_its_only_way_on_is_behind() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
    let (min, max) = ([-300.0, -128.0, 1.0], [-286.0, 128.0, 180.0]);
    put(&mut map, b"func_sags", min, max);
    let door = map.entities.last_mut().unwrap();
    for (name, value) in [
        (b"dmg".as_slice(), b"2".as_slice()),
        (b"wait", b"-1"),
        (b"rises", b"0 20 0"),
        (b"starts_at", b"0.6"),
        (b"rises_for", b"15"),
    ] {
        door.set(name, value).unwrap();
    }
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let position = |world: &World| Player::of(world, &progs, id).unwrap().position;
    for frame in 0..1800 {
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let step = navigator.step(level, Goal::Explore);
        if position(&world).x() > -200.0 {
            return;
        }
        let Step::Move(command) = step else {
            panic!("{step:?} in frame {frame}");
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    panic!("it still waits at {:?}", position(&world));
}

// spec NAV-6.25: a player that looks for the way out, and has tried all there is, waits while a step to
// the ledge where the way out is comes down
#[test]
fn a_player_on_its_way_out_waits_for_a_step_that_comes_down() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 100.0], 0.0), ([100.0, 512.0], 80.0)], None);
    map.entities[1].set(b"origin", b"-40 0 32").unwrap();
    for (min, max) in [
        ([-100.0, -128.0, 0.0], [-84.0, 128.0, 256.0]),
        ([-84.0, -60.0, 0.0], [100.0, -44.0, 256.0]),
        ([-84.0, 44.0, 0.0], [100.0, 60.0, 256.0]),
    ] {
        let wall = Item::Brush(cuboid(min, max, "rock"));
        map.entities[0].items.push(wall);
    }
    let (min, max) = ([480.0, -120.0, 80.0], [510.0, 120.0, 180.0]);
    put(&mut map, b"trigger_changelevel", min, max);
    let (min, max) = ([36.0, -43.0, 184.0], [99.0, 43.0, 224.0]);
    put(&mut map, b"func_sags", min, max);
    let door = map.entities.last_mut().unwrap();
    for (name, value) in [
        (b"rises".as_slice(), b"0 0 -23".as_slice()),
        (b"starts_at", b"0.6"),
        (b"rises_for", b"8"),
    ] {
        door.set(name, value).unwrap();
    }
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let position = |world: &World| Player::of(world, &progs, id).unwrap().position;
    for frame in 0..1440 {
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let step = navigator.step(level, Goal::Exit);
        if position(&world).x() > 200.0 {
            return;
        }
        let Step::Move(command) = step else {
            panic!("{step:?} in frame {frame}");
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    panic!("the player never got up");
}

// spec NAV-5.5: a step that has sunk for good is not waited for, as the player has not seen it come
// back
#[test]
fn a_player_does_not_wait_for_what_has_sunk_for_good() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 200.0], 0.0), ([200.0, 512.0], 80.0)], None);
    put(
        &mut map,
        b"func_sinks",
        [100.0, -128.0, 0.0],
        [200.0, 128.0, 40.0],
    );
    let to = Vec3::new(400.0, 40.0, 104.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 720);
    assert_eq!(end, Some(Step::NoRoute), "{at:?}");
}

// spec NAV-5.8: a player on a ferry over a pit, which stops at each end for a tenth of a second,
// too short for a trial of the leap off it, leaps off as it moves
#[test]
fn a_player_leaps_off_a_ferry_that_hardly_stops() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([480.0, 512.0], 0.0)], None);
    map.entities[1].set(b"origin", b"96 0 32").unwrap();
    put(
        &mut map,
        b"func_ferry",
        [40.0, -64.0, -16.0],
        [152.0, 64.0, 0.0],
    );
    let to = Vec3::new(480.0, 0.0, 24.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 1440);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

// spec NAV-5.12: a player that swims beside a thing climbs out on to it, over the surface or just
// under it
#[test]
fn a_player_climbs_out_of_water_onto_a_thing() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (top, height) in [(-12.0, 12.0), (-32.0, -8.0)] {
        let mut map = room_map(&[], None);
        let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], "*water1");
        map.entities[0].items.push(Item::Brush(pool));
        map.entities[1].set(b"origin", b"200 0 -95").unwrap();
        put(
            &mut map,
            b"func_wall",
            [360.0, -64.0, -200.0],
            [460.0, 64.0, top],
        );
        let to = Vec3::new(410.0, 0.0, height);
        let (end, at) = travelled(&progs, &compiled(&map), to, 1440);
        assert_eq!(end, Some(Step::Arrived), "{top} {at:?}");
    }
}

// spec NAV-5.2, NAV-5.3: a player on top of a thing under water swims off it to the shore
#[test]
fn a_player_swims_off_a_thing_under_water() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[], None);
    let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], "*water1");
    map.entities[0].items.push(Item::Brush(pool));
    map.entities[1].set(b"origin", b"300 0 -95").unwrap();
    put(
        &mut map,
        b"func_wall",
        [200.0, -64.0, -140.0],
        [400.0, 64.0, -124.0],
    );
    let to = Vec3::new(-100.0, 0.0, 24.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 1440);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

// spec NAV-4.10: a gate that is shut across a pool, or a hatch over the bottom of it, stops all the
// ways through it at once, and none past it
#[test]
fn a_gate_under_water_is_tried_once() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (gate, hatch) = ([250.0, -128.0, -256.0], [0.0, -128.0, -168.0]);
    for (min, max, to, end) in [
        (
            gate,
            [258.0, 128.0, 100.0],
            [400.0, 0.0, -95.0],
            Step::NoRoute,
        ),
        (
            gate,
            [258.0, 30.0, 100.0],
            [400.0, 0.0, -95.0],
            Step::Arrived,
        ),
        (
            hatch,
            [512.0, 128.0, -160.0],
            [100.0, 0.0, -220.0],
            Step::NoRoute,
        ),
        (
            hatch,
            [300.0, 128.0, -160.0],
            [100.0, 0.0, -220.0],
            Step::Arrived,
        ),
    ] {
        let mut map = room_map(&[], None);
        let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], "*water1");
        map.entities[0].items.push(Item::Brush(pool));
        map.entities[1].set(b"origin", b"100 0 -95").unwrap();
        put(&mut map, b"func_wall", min, max);
        let (mut world, nav, moves) = played(&progs, &compiled(&map));
        let mut journey = Journey::new(moves.into());
        let mut step = None;
        // The gate is tried again 6 seconds after it has stopped the player.
        for _ in 0..360 {
            let now = journey.step(
                Level {
                    map: &nav,
                    world: &world,
                    progs: &progs,
                    id: ClientId::FIRST,
                },
                Vec3::from(to),
            );
            let Step::Move(command) = now else {
                step = Some(now);
                break;
            };
            world.set_command(ClientId::FIRST, command);
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(ClientId::FIRST));
        }
        assert_eq!(step, Some(end), "{min:?} {max:?}");
    }
}

// spec NAV-4.10: a player that is stopped at a gate under water still swims away from it, though
// its box touches the gate where it is
#[test]
fn a_player_swims_away_from_a_gate() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[], None);
    let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], "*water1");
    map.entities[0].items.push(Item::Brush(pool));
    map.entities[1].set(b"origin", b"100 0 -95").unwrap();
    put(
        &mut map,
        b"func_wall",
        [226.0, -128.0, -256.0],
        [234.0, 128.0, 100.0],
    );
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let mut journey = Journey::new(moves.into());
    let far = Vec3::new(400.0, 0.0, -95.0);
    let back = Vec3::new(60.0, 60.0, -95.0);
    let mut to = far;
    let mut frame = 0_u16;
    // It is off again as soon as the gate has stopped it, well before the 6 seconds are over.
    while frame < 360 {
        match journey.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id: ClientId::FIRST,
            },
            to,
        ) {
            Step::Move(command) => world.set_command(ClientId::FIRST, command),
            Step::NoRoute if to == far => to = back,
            end => {
                assert_eq!((end, to), (Step::Arrived, back));
                return;
            }
        }
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(ClientId::FIRST));
        frame = frame.saturating_add(1);
    }
    panic!("still on its way to {to:?}");
}

// spec NAV-4.11: a player that a wind holds up in the air steers out of it to the floor beside it
#[test]
fn a_player_steers_out_of_a_wind_that_holds_it_up() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[], None);
    map.entities[1].set(b"origin", b"-250 0 60").unwrap();
    put(
        &mut map,
        b"trigger_wind",
        [-290.0, -40.0, 40.0],
        [-210.0, 40.0, 100.0],
    );
    let to = Vec3::new(-450.0, 60.0, 24.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 1440);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

// spec NAV-4.11: a blow throws a player that has no way to where it is to go towards a pit. The
// player goes against its flight, and comes down before the edge
#[test]
fn a_player_does_not_fly_on_over_an_edge() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[], None);
    map.entities[1].set(b"origin", b"-100 0 32").unwrap();
    put(
        &mut map,
        b"trigger_blow",
        [-120.0, -20.0, 0.0],
        [-80.0, 20.0, 60.0],
    );
    let shelf = cuboid([-512.0, -128.0, 100.0], [-480.0, 128.0, 116.0], "rock");
    map.entities[0].items.push(Item::Brush(shelf));
    let to = Vec3::new(-496.0, 0.0, 140.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 1440);
    assert_eq!(end, Some(Step::NoRoute));
    assert!(at.x() > -99.0 && at.z() > 0.0, "{at:?}");
}

// spec NAV-4.7: a player goes into a pool of water or of slime, and into lava only when it is in it
// already
#[test]
fn a_player_keeps_out_of_lava() {
    let id = ClientId::FIRST;
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let far = Vec3::new(300.0, 0.0, -100.0);
    let near = Vec3::new(36.0, 0.0, -100.0);
    let shore = Vec3::new(-300.0, 0.0, 24.0);
    for (liquid, start, to, goes) in [
        ("*water1", shore, far, true),
        ("*slime0", shore, far, true),
        ("*lava1", shore, far, false),
        ("*lava1", near, far, true),
        ("*lava1", near, shore, true),
    ] {
        let mut map = room_map(&[], None);
        let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        let origin = format!("{} {} {}", start.x(), start.y(), start.z());
        map.entities[1].set(b"origin", origin.as_bytes()).unwrap();
        let (world, nav, moves) = played(&progs, &compiled(&map));
        let mut journey = Journey::new(moves.into());
        let step = journey.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            to,
        );
        assert_eq!(step != Step::NoRoute, goes, "{liquid} from {start:?}");
    }
}

// spec NAV-4.17: a player that looks about goes to a floor on its own side of a pool of slime that it has
// seen, and then through the slime to a button; with water in the pool it goes to the button first. When
// it sees the way out beyond the slime it leaves at once
#[test]
fn a_player_goes_through_slime_last() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (liquid, beyond, is_dry_first) in [
        ("*slime0", b"func_dull".as_slice(), true),
        ("*water1", b"func_dull", false),
        ("*slime0", b"trigger_changelevel", false),
    ] {
        let mut map = room_map(&[([0.0, 96.0], -16.0), ([96.0, 512.0], 0.0)], None);
        let step = cuboid([-512.0, -128.0, 0.0], [-400.0, 128.0, 16.0], "rock");
        map.entities[0].items.push(Item::Brush(step));
        let pool = cuboid([0.0, -128.0, -16.0], [96.0, 128.0, -1.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        map.entities[1].set(b"origin", b"-40 0 32").unwrap();
        let (min, max) = ([150.0, -120.0, 0.0], [190.0, 120.0, 100.0]);
        put(&mut map, beyond, min, max);
        let explored = explored(&progs, &map, 4320, Goal::Exit);
        let beyond_pool = explored.path.iter().position(|at| at.x() > 110.0);
        let mut before = explored.path.iter().take(beyond_pool.unwrap());
        let is_dry = before.any(|at| at.x() < -350.0);
        assert_eq!(is_dry, is_dry_first, "{liquid} {beyond:?}");
    }
}

// spec NAV-6.34: a gate has no velocity and is open all at once, while a player presses a button. The
// player has seen it set off, so it waits beside a pool of slime and goes over the bridge that is there later
#[test]
fn a_player_sees_a_gate_that_jumps_set_off() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 200.0], -16.0), ([200.0, 512.0], 0.0)], None);
    let pool = cuboid([0.0, -128.0, -16.0], [200.0, 128.0, -1.0], "*slime0");
    map.entities[0].items.push(Item::Brush(pool));
    for (min, max) in [
        ([-511.0, -60.0, 0.0], [-504.0, 60.0, 60.0]),
        ([250.0, -120.0, 0.0], [290.0, 120.0, 100.0]),
    ] {
        put(&mut map, b"func_dull", min, max);
    }
    for (min, max, way, starts_at) in [
        (
            [-150.0, -127.0, 0.0],
            [-140.0, 127.0, 120.0],
            b"0 0 124".as_slice(),
            b"2",
        ),
        (
            [1.0, -127.0, 108.0],
            [199.0, 127.0, 120.0],
            b"0 0 -120",
            b"6",
        ),
    ] {
        put(&mut map, b"func_hops", min, max);
        let hops = map.entities.last_mut().unwrap();
        hops.set(b"rises", way).unwrap();
        hops.set(b"starts_at", starts_at).unwrap();
    }
    let path = explored(&progs, &map, 4320, Goal::Exit).path;
    let beyond = path.iter().position(|at| at.x() > 215.0).unwrap();
    let mut before = path.iter().take(beyond);
    assert!(before.all(|at| at.z() > 20.0), "it goes into the slime");
}

// spec NAV-4.29: something holds a player up on its way to a leap over lava, for any time. The time for the
// move may be over while the player is in the air. It goes on with the leap, and does not fall into the
// lava
#[test]
fn a_player_in_the_air_goes_on_with_its_leap() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 150.0], -200.0), ([150.0, 512.0], 0.0)], None);
    let pool = cuboid([0.0, -128.0, -200.0], [150.0, 128.0, -80.0], "*lava1");
    map.entities[0].items.push(Item::Brush(pool));
    map.entities[1].set(b"origin", b"-100 0 32").unwrap();
    let (min, max) = ([400.0, -120.0, 0.0], [510.0, 120.0, 100.0]);
    put(&mut map, b"trigger_changelevel", min, max);
    let bsp = compiled(&map);
    let id = ClientId::FIRST;
    for held_until in (60..170).step_by(5) {
        let (mut world, nav, _) = played(&progs, &bsp);
        let player = |world: &World| Player::of(world, &progs, id).unwrap();
        let mut navigator = Navigator::new(&nav, &player(&world));
        let mut frame = 0;
        while player(&world).position.x() < 200.0 {
            let level = Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            };
            let Step::Move(command) = navigator.step(level, Goal::Exit) else {
                panic!("held for {held_until}: no way in frame {frame}");
            };
            let is_held = (20..held_until).contains(&frame);
            let command = if is_held { UserCmd::default() } else { command };
            world.set_command(id, command);
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
            let at = player(&world).position;
            assert!(at.z() > -40.0, "held for {held_until}: {at:?}");
            frame += 1;
            assert!(frame < 1440, "held for {held_until}: {at:?}");
        }
    }
}

// spec NAV-4.28: a bridge comes down over a pool of slime. A player that would go through the slime to a
// button waits for the bridge, and goes over it
#[test]
fn a_player_waits_for_a_bridge_before_it_goes_through_slime() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 96.0], -16.0), ([96.0, 512.0], 0.0)], None);
    let pool = cuboid([0.0, -128.0, -16.0], [96.0, 128.0, -1.0], "*slime0");
    map.entities[0].items.push(Item::Brush(pool));
    let (min, max) = ([150.0, -120.0, 0.0], [190.0, 120.0, 100.0]);
    put(&mut map, b"func_dull", min, max);
    let (min, max) = ([1.0, -127.0, 108.0], [95.0, 127.0, 120.0]);
    put(&mut map, b"func_sags", min, max);
    let bridge = map.entities.last_mut().unwrap();
    for (name, value) in [
        (b"rises".as_slice(), b"0 0 -20".as_slice()),
        (b"starts_at", b"0.6"),
        (b"rises_for", b"6"),
    ] {
        bridge.set(name, value).unwrap();
    }
    let path = explored(&progs, &map, 4320, Goal::Exit).path;
    let beyond = path.iter().position(|at| at.x() > 110.0).unwrap();
    let mut before = path.iter().take(beyond);
    assert!(before.all(|at| at.z() > 20.0), "it goes into the slime");
}

// spec NAV-4.24: a player that begins under slime comes out on the shore beside it, and does not first
// look at what else there is in the slime; one that begins under water does
#[test]
fn a_player_gets_out_of_slime_before_it_looks_about() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (liquid, is_out_first) in [("*slime0", true), ("*water1", false)] {
        let mut map = room_map(&[], None);
        let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        map.entities[1].set(b"origin", b"250 0 -60").unwrap();
        let explored = explored(&progs, &map, 2160, Goal::Exit);
        let shore = explored.path.iter().position(|at| at.z() > 20.0).unwrap();
        let mut before = explored.path.iter().take(shore);
        let is_further_in = before.any(|at| at.x() > 270.0);
        assert_eq!(!is_further_in, is_out_first, "{liquid}");
    }
}

// spec NAV-4.25: four steps sink into a pit and stand on most of its floor. A player goes down them to
// the part that is left, and not first at what is under them
#[test]
fn a_player_goes_down_stairs_that_have_sunk() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], -120.0)], None);
    for (west, way) in [
        (0.0, b"0 0 -16".as_slice()),
        (90.0, b"0 0 -32"),
        (180.0, b"0 0 -48"),
        (270.0, b"0 0 -64"),
    ] {
        let (min, max) = ([west, -128.0, -118.0], [west + 90.0, 128.0, 0.0]);
        put(&mut map, b"func_sags", min, max);
        let step = map.entities.last_mut().unwrap();
        for (name, value) in [
            (b"rises".as_slice(), way),
            (b"starts_at", b"2"),
            (b"rises_for", b"1"),
        ] {
            step.set(name, value).unwrap();
        }
    }
    let (min, max) = ([450.0, -120.0, -120.0], [510.0, 120.0, -20.0]);
    put(&mut map, b"trigger_changelevel", min, max);
    let explored = explored(&progs, &map, 2880, Goal::Exit);
    assert!(explored.left && explored.frame < 360, "{}", explored.frame);
}

// spec NAV-4.25: a gate comes down on the ledge that a player is to climb, and goes up again after half a
// minute. The player waits for it, and does not say that there is no way
#[test]
fn a_player_waits_for_a_gate_that_opens_by_itself() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
    let (min, max) = ([0.0, -127.0, 120.0], [80.0, 127.0, 240.0]);
    put(&mut map, b"func_trap", min, max);
    let gate = map.entities.last_mut().unwrap();
    for (name, value) in [
        (b"rises".as_slice(), b"0 0 -103".as_slice()),
        (b"wait", b"60"),
        (b"cnt", b"3"),
    ] {
        gate.set(name, value).unwrap();
    }
    let (min, max) = ([480.0, -120.0, 16.0], [510.0, 120.0, 116.0]);
    put(&mut map, b"trigger_changelevel", min, max);
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let mut ends = Vec::new();
    for frame in 0..2880 {
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        // It stands until the gate is down.
        if frame < 180 {
            navigator.look(level);
        } else {
            let step = navigator.step(level, Goal::Exit);
            let command = match step {
                Step::Move(command) => command,
                Step::Arrived | Step::NoRoute => UserCmd::default(),
            };
            if !matches!(step, Step::Move(_)) && ends.last() != Some(&step) {
                ends.push(step);
            }
            world.set_command(id, command);
        }
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    assert_eq!(ends, []);
}

// spec NAV-4.24: the way up from a pool of slime is a lift that stands in it. A player that begins there
// goes to the shore first, and does not wait in the slime. Then it goes in for the lift, and rides it
#[test]
fn a_player_goes_into_slime_for_a_lift() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = pool_with("*slime0", b"func_paternoster", -60.0);
    map.entities[1].set(b"origin", b"150 0 -100").unwrap();
    let path = explored(&progs, &map, 1440, Goal::ExploreEverything).path;
    let first = |is_there: fn(&Vec3) -> bool| path.iter().position(is_there);
    let shore = first(|at| at.z() > 20.0 && at.x() < 20.0);
    let ledge = first(|at| at.x() > 345.0);
    assert!(shore.is_some() && shore < ledge, "{shore:?} {ledge:?}");
}

/// A pool of slime under a shore too high to climb. A wall with a gap at its north end is across the
/// pool. Past it is a lift, which goes up from under the slime to the way out when it is touched.
fn deep_pool() -> MapFile {
    let mut map = room_map(&[], None);
    for (min, max, texture) in [
        ([0.0, -128.0, -256.0], [512.0, 128.0, -100.0], "*slime0"),
        ([240.0, -128.0, -256.0], [256.0, 50.0, 256.0], "rock"),
    ] {
        map.entities[0]
            .items
            .push(Item::Brush(cuboid(min, max, texture)));
    }
    let (min, max) = ([340.0, -127.0, -190.0], [500.0, 0.0, -180.0]);
    put(&mut map, b"func_plat", min, max);
    let (min, max) = ([330.0, -127.0, 0.0], [511.0, 10.0, 100.0]);
    put(&mut map, b"trigger_changelevel", min, max);
    map.entities[1].set(b"origin", b"60 -80 -150").unwrap();
    map
}

// spec NAV-4.27: a player in slime that knows no way out looks behind the wall in there and finds the
// lift
#[test]
fn a_player_looks_for_the_way_out_of_slime_in_there() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let explored = explored(&progs, &deep_pool(), 2880, Goal::Exit);
    assert!(explored.left, "{:?}", explored.path.last());
}

// spec NAV-5.16: a lift picks up a player that swims through a pool, at any point of its way, and the
// time for the move that it was making is over. It rides, and does not make the next move, which it has
// tried in the water
#[test]
fn a_swimmer_that_a_lift_picks_up_stays_on_it() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[], None);
    add_pool(&mut map, 512.0);
    map.entities[1].set(b"origin", b"50 0 -120").unwrap();
    let lift = ([100.0, 90.0, -250.0], [130.0, 120.0, -240.0]);
    put(&mut map, b"func_wall", lift.0, lift.1);
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let bodies = world.bodies(&progs);
    let lift = bodies.iter().find(|body| body.classname == b"func_wall");
    let lift = lift.unwrap().number;
    let mut journey = Journey::new(moves.into());
    let to = Vec3::new(450.0, -60.0, -200.0);
    let mut rides = 0;
    for _ in 0..1440 {
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let me = Player::of(&world, &progs, id).unwrap();
        if me.is_swimming && !me.on_ground {
            let mut picked_up = world.clone();
            for (edict, field, value) in [
                (id.edict(), "flags", QcValue::Float(512.0)),
                (id.edict(), "groundentity", QcValue::Entity(lift)),
                (lift, "velocity", QcValue::Vector([0.0, 0.0, 50.0])),
            ] {
                picked_up
                    .set_field_value(&progs, edict, field, &value)
                    .unwrap();
            }
            picked_up.set_time(world.time() + 60.0);
            let middle = Player::of(&picked_up, &progs, id).unwrap();
            let to_middle = middle.platform_position.unwrap() - me.position;
            let level = Level {
                world: &picked_up,
                ..level
            };
            let step = journey.clone().step(level, to);
            let Step::Move(command) = step else {
                break;
            };
            let yaw = to_middle.y().atan2(to_middle.x()).to_degrees();
            assert_eq!(command.angles, [0.0, yaw, 0.0], "at {:?}", me.position);
            rides += 1;
        }
        let Step::Move(command) = journey.step(level, to) else {
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    assert!(rides > 100, "{rides}");
}

// spec NAV-4.18: a player that is thrown down from the floor that its move starts on goes on from
// where it is, and does not run back to under the start
#[test]
fn a_player_off_the_floor_of_its_move_chooses_anew() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (mut world, nav, moves) = played(&progs, &room(&[([0.0, 512.0], -100.0)]));
    let id = ClientId::FIRST;
    let mut journey = Journey::new(moves.into());
    let position = |world: &World| Player::of(world, &progs, id).unwrap().position;
    let thrown = Vec3::new(200.0, 0.0, -75.0);
    for frame in 0..108 {
        if frame == 36 {
            assert!(position(&world).x() < -100.0, "on its way to the ledge");
            let at = QcValue::Vector(thrown.get());
            world
                .set_field_value(&progs, id.edict(), "origin", &at)
                .unwrap();
        }
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let step = journey.step(level, Vec3::new(400.0, 0.0, -76.0));
        let Step::Move(command) = step else {
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    let at = position(&world);
    assert!(at.x() > thrown.x() + 100.0, "{at:?}");
}

// spec NAV-4.18: a player on its way to the ledge that its move starts from runs over the top of a
// thing in the floor, one step high, and goes on with its move
#[test]
fn a_player_runs_over_a_step_to_the_start_of_its_move() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], -100.0)], None);
    let (min, max) = ([-160.0, -60.0, 0.0], [-110.0, 60.0, 8.0]);
    put(&mut map, b"func_wall", min, max);
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let mut journey = Journey::new(moves.into());
    let position = |world: &World| Player::of(world, &progs, id).unwrap().position;
    let mut furthest = position(&world).x();
    let mut highest = f32::NEG_INFINITY;
    for _ in 0..360 {
        let at = position(&world);
        assert!(
            at.x() > 0.0 || at.x() > furthest - 1.0,
            "it turns back at {at:?}"
        );
        furthest = furthest.max(at.x());
        highest = highest.max(at.z());
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let Step::Move(command) = journey.step(level, Vec3::new(400.0, 0.0, -76.0)) else {
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    assert!(furthest > 300.0 && highest > 30.0, "{furthest} {highest}");
}

// spec NAV-4.7: a thing under 8 units of lava is as much in it as the floor of the pool is
#[test]
fn a_player_keeps_off_a_thing_that_lava_covers() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (liquid, end) in [("*water1", Step::Arrived), ("*lava1", Step::NoRoute)] {
        let mut map = room_map(&[], None);
        let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        put(
            &mut map,
            b"func_wall",
            [0.0, -128.0, -40.0],
            [200.0, 128.0, -24.0],
        );
        let to = Vec3::new(100.0, 0.0, 0.0);
        let (came_to, at) = travelled(&progs, &compiled(&map), to, 1440);
        assert_eq!(came_to, Some(end), "{liquid} {at:?}");
    }
}

// spec NAV-4.7: a player on an island in lava, with nothing left to try there, goes through the
// lava to the shore, and leaves by the way out there; one on the shore, which has two floors, does
// not go to the island
#[test]
fn a_player_goes_through_lava_when_there_is_no_other_way() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (start, exit) in [(480.0, -500.0), (-400.0, 460.0)] {
        let mut map = room_map(&[([448.0, 512.0], 0.0), ([-300.0, -200.0], 8.0)], None);
        let pool = cuboid([0.0, -128.0, -256.0], [448.0, 128.0, -16.0], "*lava1");
        map.entities[0].items.push(Item::Brush(pool));
        let origin = format!("{start} 0 32");
        map.entities[1].set(b"origin", origin.as_bytes()).unwrap();
        put(
            &mut map,
            b"trigger_changelevel",
            [exit, -120.0, 0.0],
            [exit + 40.0, 120.0, 100.0],
        );
        let explored = explored(&progs, &map, 4320, Goal::Exit);
        assert_eq!(explored.left, start > 0.0, "from {start}");
    }
}

/// A shore, and to its east a ledge in a pool.
#[derive(Clone, Copy, Debug)]
struct PoolLedge {
    /// How high the ledge is. The shore is at 0.
    height: f64,
    /// What fills the pool on each side of the ledge, 20 units below it. Without it the floor is there.
    liquids: [Option<&'static str>; 2],
    /// Whether the way out of the level is on the ledge.
    has_exit: bool,
    /// Whether there is a step between the two at first, which sinks into the pool for good.
    has_step: bool,
}

impl PoolLedge {
    /// Whether the player goes over the shore before it goes to the ledge. It goes to the ledge in the
    /// end.
    fn is_shore_first(self) -> bool {
        let progs_bytes = progs_of(GAME);
        let progs = Progs::read(&progs_bytes).unwrap();
        let mut map = room_map(&[([60.0, 160.0], self.height)], None);
        for (liquid, [from, to]) in self.liquids.into_iter().zip([[0.0, 60.0], [160.0, 512.0]]) {
            let (bottom, top) = match liquid {
                Some(_) => (-256.0, self.height - 20.0),
                None => (-300.0, self.height),
            };
            let (min, max) = ([from, -128.0, bottom], [to, 128.0, top]);
            let pool = cuboid(min, max, liquid.unwrap_or("rock"));
            map.entities[0].items.push(Item::Brush(pool));
        }
        map.entities[1].set(b"origin", b"-40 0 32").unwrap();
        if self.has_exit {
            let (min, max) = (
                [80.0, -120.0, self.height],
                [140.0, 120.0, self.height + 90.0],
            );
            put(&mut map, b"trigger_changelevel", min, max);
        }
        if self.has_step {
            let top = self.height / 2.0;
            put(
                &mut map,
                b"func_sags",
                [1.0, -127.0, top - 16.0],
                [59.0, 127.0, top],
            );
            let step = map.entities.last_mut().unwrap();
            for (name, value) in [
                (b"rises".as_slice(), b"0 0 -400".as_slice()),
                (b"starts_at", b"0.9"),
                (b"rises_for", b"0.3"),
            ] {
                step.set(name, value).unwrap();
            }
        }
        let explored = explored(&progs, &map, 14_400, Goal::Exit);
        assert_eq!(explored.left, self.has_exit, "{self:?}");
        let ledge = explored.path.iter().position(|at| at.x() > 50.0).unwrap();
        let shore = explored.path.iter().position(|at| at.x() < -430.0);
        // It uses each thing again for two minutes before it goes to a dead end.
        let two_minutes = 8640;
        let is_dead_end =
            !self.has_exit && self.height < -45.0 && self.liquids[0] == self.liquids[1];
        assert_eq!(
            ledge > two_minutes,
            is_dead_end && self.liquids[0].is_some()
        );
        shore.is_some_and(|shore| shore < ledge)
    }
}

// spec NAV-4.20: a player looks at all of the shore before it leaps down to a low ledge in lava, from
// which it cannot come back, also when a step that led back has sunk. It goes to the ledge first when the way out is there, when it can come
// back, when there is no lava, and when more of the level lies beyond
#[test]
fn a_player_goes_to_look_at_a_ledge_in_lava_last() {
    let lava = Some("*lava1");
    let low = PoolLedge {
        height: -90.0,
        liquids: [lava, lava],
        has_exit: false,
        has_step: false,
    };
    let by_step = PoolLedge {
        has_step: true,
        ..low
    };
    let (exit, high) = (
        PoolLedge {
            has_exit: true,
            ..low
        },
        PoolLedge {
            height: -30.0,
            ..low
        },
    );
    let [dry, large] =
        [[None, None], [lava, Some("*water1")]].map(|liquids| PoolLedge { liquids, ..low });
    for (ledge, is_shore_first) in [
        (low, true),
        (by_step, true),
        (exit, false),
        (high, false),
        (dry, false),
        (large, false),
    ] {
        assert_eq!(ledge.is_shore_first(), is_shore_first, "{ledge:?}");
    }
}

// spec NAV-6.26: a thing stands on a step, and the player does not come up there. It gives that up for
// the door in the far wall, which never opens
#[test]
fn a_player_puts_off_a_place_that_it_fails_to_come_to() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let floors = [
        ([0.0, 200.0], 0.0),
        ([200.0, 260.0], 8.0),
        ([260.0, 512.0], 200.0),
    ];
    let mut map = room_map(&floors, None);
    put(
        &mut map,
        b"func_wall",
        [200.0, -128.0, 8.0],
        [260.0, 128.0, 90.0],
    );
    put(
        &mut map,
        b"func_door",
        [-512.0, -40.0, 0.0],
        [-500.0, 40.0, 100.0],
    );
    map.entities[1].set(b"origin", b"-40 0 32").unwrap();
    let explored = explored(&progs, &map, 18_000, Goal::Exit);
    let by_the_step = explored.path.iter().filter(|at| at.x() > 150.0).count();
    assert!(by_the_step < 1800, "{by_the_step}");
}

// spec NAV-4.3: a player that has tried three times to come to a floor that a thing lies over gives
// it up
#[test]
fn a_player_gives_up_a_move_that_goes_on_failing() {
    let id = ClientId::FIRST;
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let to = Vec3::new(150.0, 0.0, 16.0);
    let mut map = room_map(&[([0.0, 100.0], 0.0), ([100.0, 512.0], -8.0)], None);
    put(
        &mut map,
        b"func_wall",
        [100.0, -128.0, -8.0],
        [512.0, 128.0, 32.0],
    );
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let mut journey = Journey::new(moves.into());
    let mut tried_in = [0_u32; 2];
    for tried in &mut tried_in {
        for _ in 0..4320 {
            if let Step::Move(command) = journey.step(
                Level {
                    map: &nav,
                    world: &world,
                    progs: &progs,
                    id,
                },
                to,
            ) {
                *tried += 1;
                world.set_command(id, command);
            }
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
        }
    }
    assert!(tried_in[0] > 0 && tried_in[1] == 0, "{tried_in:?}");
}

// spec NAV-4.3, NAV-6.7: a door opens by itself after a minute, when the player has long given up
// the way past it, and the player takes that way up again
#[test]
fn an_explorer_takes_up_a_way_that_it_gave_up() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"func_late",
        [0.0, -127.0, 0.0],
        [16.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 8.0],
        [510.0, 120.0, 100.0],
    );
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame > 4320, "{}", explored.frame);
}

/// The frame in which a player comes up on a ledge, when a monster that stands there dies after
/// `seconds` or leaves after 50.
fn ledge_climbed_after(seconds: u32) -> Option<u32> {
    let id = ClientId::FIRST;
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let to = Vec3::new(300.0, 0.0, 64.0);
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 40.0)], None);
    let mut guard = Entity::new();
    guard.set(b"classname", b"monster_guard").unwrap();
    guard.set(b"origin", b"40 0 64").unwrap();
    map.push_entity(guard);
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let mut journey = Journey::new(moves.into());
    for frame in 0..8640 {
        if Some(frame) == seconds.checked_mul(72) {
            let bodies = world.bodies(&progs);
            let guard = bodies
                .iter()
                .find(|body| body.classname == b"monster_guard");
            if let Some(guard) = guard {
                let none = QcValue::Float(0.0);
                world
                    .set_field_value(&progs, guard.number, "solid", &none)
                    .unwrap();
            }
        }
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let command = match journey.step(level, to) {
            Step::Move(command) => command,
            Step::NoRoute => UserCmd::default(),
            Step::Arrived => return Some(frame),
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    None
}

// spec NAV-4.14: a monster stands on a ledge for 50 seconds. The player has not given up the jumps
// up there when it is gone
#[test]
fn a_player_waits_for_a_monster_to_go() {
    assert!(ledge_climbed_after(60).is_some());
}

// spec NAV-4.22: a player goes up on a ledge as soon as the monster that stood there is dead
#[test]
fn a_player_goes_on_once_nobody_stands_in_its_way() {
    let dead_at = 20;
    let climbed = ledge_climbed_after(dead_at).unwrap();
    assert!(
        (dead_at * 72..(dead_at + 5) * 72).contains(&climbed),
        "{climbed}"
    );
}

/// How a player of the QuakeC `game` comes out that is to go along a corridor and up on a ledge past a `classname` at `origin`,
/// which stands there in each trial that the player makes and never in the game.
fn way_shut_in_trials(game: &str, classname: &[u8], origin: &[u8]) -> (Option<Step>, Vec3) {
    let progs_bytes = progs_of(game);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 40.0)], None);
    for [from, to] in [[-128.0, -20.0], [20.0, 128.0]] {
        let wall = cuboid([-512.0, from, 0.0], [512.0, to, 256.0], "rock");
        map.entities[0].items.push(Item::Brush(wall));
    }
    let mut blocker = Entity::new();
    blocker.set(b"classname", classname).unwrap();
    blocker.set(b"origin", origin).unwrap();
    map.push_entity(blocker);
    let to = Vec3::new(300.0, 0.0, 64.0);
    travelled(&progs, &compiled(&map), to, 8640)
}

// spec NAV-4.31: a monster that comes to a ledge only in the trials keeps the jumps there out of the
// player's routes. The player gives up, and does not try them for ever
#[test]
fn a_player_gives_up_a_way_that_is_shut_in_each_trial() {
    let (end, at) = way_shut_in_trials(GAME, b"monster_steps_in", b"40 0 64");
    assert_eq!(end, Some(Step::NoRoute), "{at:?}");
}

// spec NAV-4.32: a player whose origin is at its feet, as Hexen II's is, does not take itself for
// someone who stood in the way and has left. What stops it here is right before it, and is not alive
#[test]
fn a_player_is_not_in_its_own_way() {
    let sized = "'-16 -16 -24', '16 16 32');\n    setorigin(self, spot.origin);";
    assert_eq!(GAME.matches(sized).count(), 1);
    let from_feet = "'-16 -16 0', '16 16 56');\n    setorigin(self, spot.origin - '0 0 24');";
    let game = GAME
        .replace(sized, from_feet)
        .replace("if (player.origin_z > 30)", "if (player.origin_x > -398)");
    let (end, at) = way_shut_in_trials(&game, b"info_steps_in", b"-360 0 24");
    assert_eq!(end, Some(Step::NoRoute), "{at:?}");
}

// spec NAV-4.3, NAV-6.5: a player that uses each thing once has given up the way past a door, and
// takes it up when the button works that opens the door
#[test]
fn an_explorer_takes_up_a_way_when_something_works() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    for (class, min, max) in [
        (
            b"func_door".as_slice(),
            [0.0, -127.0, 0.0],
            [16.0, 127.0, 200.0],
        ),
        (
            b"func_shot_late",
            [-60.0, 110.0, 130.0],
            [-30.0, 127.0, 160.0],
        ),
    ] {
        put(&mut map, class, min, max);
    }
    let mut key = Entity::new();
    key.set(b"classname", b"item_key").unwrap();
    key.set(b"origin", b"400 0 40").unwrap();
    map.push_entity(key);
    assert!(explored(&progs, &map, 7200, Goal::Explore).has_key);
}

// spec NAV-5.4: a player gets on to a thing in a doorway narrower than the thing's top, and off it
#[test]
fn a_player_crosses_the_sill_of_a_narrow_doorway() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 200.0], 0.0), ([232.0, 512.0], 0.0)], None);
    // Walls 200 to 232 with a doorway of 40 between them, 60 high over a sill that goes far into
    // both.
    for [from, to, low] in [[-128.0, 40.0, 0.0], [80.0, 128.0, 0.0], [40.0, 80.0, 76.0]] {
        let wall = cuboid([200.0, from, low], [232.0, to, 256.0], "rock");
        map.entities[0].items.push(Item::Brush(wall));
    }
    let mut sill = Entity::new();
    sill.set(b"classname", b"func_wall").unwrap();
    let across = cuboid([200.0, -128.0, -16.0], [232.0, 128.0, 16.0], "rock");
    sill.items.push(Item::Brush(across));
    map.push_entity(sill);
    let to = Vec3::new(400.0, 0.0, 24.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 1080);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

// spec NAV-5.6: a player walks at a door across its way that takes 1.5 seconds to open once it is
// touched, and the trial waits for the door
#[test]
fn a_trial_waits_for_a_door_that_opens() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 216.0], 0.0), ([216.0, 512.0], 16.0)], None);
    let mut door = Entity::new();
    door.set(b"classname", b"func_opens").unwrap();
    let leaf = cuboid([180.0, -127.0, 0.0], [196.0, 127.0, 200.0], "rock");
    door.items.push(Item::Brush(leaf));
    map.push_entity(door);
    let to = Vec3::new(400.0, 0.0, 40.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 1080);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

/// How a player that explores a level came out.
struct Explored {
    /// Whether it left the level, and in what frame, or in which it was last seen.
    left: bool,
    frame: u32,
    /// How many places it knew after six frames, and at the end.
    known: [usize; 2],
    /// Whether it had the key at the end.
    has_key: bool,
    /// Where it was in each frame.
    path: Vec<Vec3>,
}

/// The game of `map`, with a player in it that knows nothing of it and shoots at what its navigator
/// has it shoot at, until it is out of the level or `frames` are over.
fn explored(progs: &Progs<'_>, map: &MapFile, frames: u32, goal: Goal) -> Explored {
    explored_with(&mut None, progs, map, frames, goal)
}

/// As [`explored`], by a player that knows what `navigator` knows, and leaves what it knows there.
fn explored_with(
    navigator: &mut Option<Navigator>,
    progs: &Progs<'_>,
    map: &MapFile,
    frames: u32,
    goal: Goal,
) -> Explored {
    let id = ClientId::FIRST;
    let (mut world, nav, _) = played(progs, &compiled(map));
    // The time goes on when a level begins again (BOT-12.6). No test plays for so long before.
    if navigator.is_some() {
        world.set_time(1000.0);
    }
    let navigator = navigator
        .get_or_insert_with(|| Navigator::new(&nav, &Player::of(&world, progs, id).unwrap()));
    let mut bot = Mind::new(id, Skill::Hard, 1);
    let float = |world: &World, name| match world.edict_field(progs, id.edict(), name) {
        Some(QcValue::Float(value)) => value,
        other => panic!("{name}: {other:?}"),
    };
    let mut result = Explored {
        left: false,
        frame: 0,
        known: [0; 2],
        has_key: false,
        path: Vec::new(),
    };
    while result.frame < frames && !result.left {
        let bodies = world.bodies(progs);
        let view = View {
            me: bodies
                .iter()
                .find(|body| body.number == id.edict())
                .unwrap(),
            bodies: &bodies,
            collision: world.collision(),
            seen: &[],
            mode: Mode::Coop,
            time: world.time(),
            frametime: FRAME,
        };
        let game = Level {
            map: &nav,
            world: &world,
            progs,
            id,
        };
        result.path.push(view.me.origin);
        let command = bot.walk_to(&view, &Weapons::id(), navigator, goal, game);
        world.set_command(id, command);
        world.frame(progs, FRAME).unwrap();
        drop(world.take_messages(id));
        result.frame = result.frame.saturating_add(1);
        result.known[usize::from(result.frame > 6)] = navigator.known().0;
        result.left = float(&world, "solid").abs() < 1.0;
    }
    result.has_key = float(&world, "has_key") > 0.0;
    result
}

/// Puts an entity of `class` with the brush from `min` to `max` in `map`.
pub(crate) fn put(map: &mut MapFile, class: &[u8], min: [f64; 3], max: [f64; 3]) {
    let mut entity = Entity::new();
    entity.set(b"classname", class).unwrap();
    entity
        .set(
            b"targetname",
            if [
                b"func_door".as_slice(),
                b"func_brief",
                b"func_ajar",
                b"func_step",
                b"func_block",
            ]
            .contains(&class)
            {
                b"door"
            } else {
                b""
            },
        )
        .unwrap();
    entity.items.push(Item::Brush(cuboid(min, max, "rock")));
    map.push_entity(entity);
}

/// A room with a door across it at x 0 that something opens, and the way out at its far end.
pub(crate) fn shut_room() -> MapFile {
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"func_door",
        [0.0, -127.0, 0.0],
        [16.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 8.0],
        [510.0, 120.0, 100.0],
    );
    map
}

// spec NAV-6.1, NAV-6.2, NAV-6.3, NAV-6.4: a player that knows nothing of a level does not know
// what is behind its shut door; it shoots a button that it cannot reach, which opens the door, and
// leaves by the way out
#[test]
fn an_explorer_shoots_a_button_it_cannot_reach() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    put(
        &mut map,
        b"func_shot",
        [-60.0, 110.0, 130.0],
        [-30.0, 127.0, 160.0],
    );
    let explored = explored(&progs, &map, 1440, Goal::Exit);
    assert!(explored.left);
    assert_eq!(explored.known[0], 1, "the floor before the door");
    assert!(explored.known[1] > 1);
}

// spec NAV-6.1: a player shoots at a box around an altar, whose middle no one sees
#[test]
fn an_explorer_shoots_at_an_altar() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    let altar = cuboid([-100.0, 80.0, 0.0], [-60.0, 128.0, 60.0], "rock");
    map.entities[0].items.push(Item::Brush(altar));
    put(
        &mut map,
        b"trigger_altar",
        [-102.0, 78.0, 1.0],
        [-58.0, 127.0, 62.0],
    );
    assert!(explored(&progs, &map, 1440, Goal::Exit).left);
}

// spec NAV-6.3: a panel opens when the player comes near, before the player can press it, and shuts
// behind it. The player does not come back to press it, and goes to the key that has come to lie
// far off
#[test]
fn an_explorer_does_not_come_back_to_what_opens_by_itself() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 300.0], 0.0), ([300.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"func_nears",
        [500.0, -20.0, 8.0],
        [512.0, 20.0, 80.0],
    );
    put_item(&mut map, "-480 100 32", "3");
    assert!(explored(&progs, &map, 1080, Goal::Exit).has_key);
}

// spec NAV-6.13: a player shoots a shutter open from far off, finds it shut again when it comes
// there, and shoots it again at once
#[test]
fn an_explorer_opens_again_what_has_shut() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"func_shutter",
        [0.0, -127.0, 0.0],
        [16.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 8.0],
        [510.0, 120.0, 100.0],
    );
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 720, "{}", explored.frame);
}

// spec NAV-5.6: the top of a shutter that is shot open is the bridge over a pit for half a second.
// A player that has seen it there does not wait for it once it has shut, as nothing is about to
// move it, and shoots it again
#[test]
fn an_explorer_does_not_wait_for_what_nothing_moves() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([64.0, 512.0], 0.0)], None);
    put(
        &mut map,
        b"func_shutter",
        [2.0, -127.0, 0.0],
        [62.0, 127.0, 210.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 8.0],
        [510.0, 120.0, 100.0],
    );
    let explored = explored(&progs, &map, 14400, Goal::Exit);
    assert!(explored.left && explored.frame < 1000, "{}", explored.frame);
}

// spec NAV-6.13: a door shuts before the player is at it; the player presses the button again that
// opened it
#[test]
fn an_explorer_presses_again_what_opened_a_door() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"func_brief",
        [0.0, -127.0, 0.0],
        [16.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"func_pressed",
        [-300.0, 110.0, 0.0],
        [-270.0, 127.0, 60.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 8.0],
        [510.0, 120.0, 100.0],
    );
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 1000, "{}", explored.frame);
}

// spec NAV-6.15: a player presses the button beside it before the things further off
#[test]
fn an_explorer_uses_the_nearest_first() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    for x in [-60.0, -100.0, -140.0, -180.0] {
        let (min, max) = ([x, 110.0, 0.0], [x + 20.0, 127.0, 60.0]);
        put(&mut map, b"func_dull", min, max);
    }
    put(
        &mut map,
        b"func_pressed",
        [-420.0, 110.0, 0.0],
        [-390.0, 127.0, 60.0],
    );
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 600, "{}", explored.frame);
}

// spec NAV-6.14: a player that ran at a locked door takes its key and goes straight back to it,
// past other things to press
#[test]
fn an_explorer_takes_a_key_straight_to_its_door() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"func_locked",
        [-340.0, -127.0, 0.0],
        [-324.0, 127.0, 200.0],
    );
    for y in [-90.0, -70.0, -50.0, 70.0, 90.0] {
        put(
            &mut map,
            b"func_dull",
            [-511.0, y, 0.0],
            [-504.0, y + 12.0, 60.0],
        );
    }
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 8.0],
        [510.0, 120.0, 100.0],
    );
    let mut key = Entity::new();
    key.set(b"classname", b"item_shared").unwrap();
    key.set(b"origin", b"-440 -100 32").unwrap();
    map.push_entity(key);
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 864, "{}", explored.frame);
}

// spec NAV-4.17: the key of a locked door lies on the other side of a pool of slime. A player goes
// through the slime for it, and back to the door, before it tries the buttons beside each
#[test]
fn a_player_goes_through_slime_for_a_key_first() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 100.0], -16.0), ([100.0, 512.0], 0.0)], None);
    let slime = cuboid([0.0, -128.0, -16.0], [100.0, 128.0, -1.0], "*slime0");
    map.entities[0].items.push(Item::Brush(slime));
    map.entities[1].set(b"origin", b"350 0 32").unwrap();
    let door = ([420.0, -127.0, 0.0], [436.0, 127.0, 200.0]);
    put(&mut map, b"func_locked", door.0, door.1);
    for y in [-120.0, -90.0, -60.0, 60.0, 90.0] {
        for x in [-511.0, 110.0] {
            let (min, max) = ([x, y, 0.0], [x + 7.0, y + 12.0, 60.0]);
            put(&mut map, b"func_dull", min, max);
        }
    }
    let exit = ([480.0, -120.0, 8.0], [510.0, 120.0, 100.0]);
    put(&mut map, b"trigger_changelevel", exit.0, exit.1);
    let mut key = Entity::new();
    key.set(b"classname", b"item_shared").unwrap();
    key.set(b"origin", b"-300 0 32").unwrap();
    map.push_entity(key);
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    let mut path = explored.path.iter();
    assert!(path.any(|at| at.x() > 390.0), "it tries the door first");
    assert!(path.any(|at| at.x() < -280.0), "it takes the key");
    let back = path.position(|at| at.x() > 390.0);
    assert!(
        explored.left && back.is_some_and(|frames| frames < 432),
        "{back:?}"
    );
}

// spec NAV-6.28: a button has gone up out of reach before a player sees it. The player begins again,
// finds the button at its first rest, and presses it there
#[test]
fn an_explorer_learns_anew_where_to_press_a_button_that_is_back() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let map = |starts_at: &[u8]| {
        let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
        for (min, max) in [
            ([0.0, -128.0, 0.0], [10.0, 60.0, 256.0]),
            ([100.0, -60.0, 0.0], [110.0, 128.0, 256.0]),
            ([180.0, -128.0, 0.0], [245.0, -40.0, 256.0]),
            ([295.0, -128.0, 0.0], [360.0, -40.0, 256.0]),
        ] {
            let wall = Item::Brush(cuboid(min, max, "rock"));
            map.entities[0].items.push(wall);
        }
        let (min, max) = ([420.0, -127.0, 0.0], [430.0, 127.0, 200.0]);
        put(&mut map, b"func_door", min, max);
        let (min, max) = ([480.0, -120.0, 0.0], [510.0, 120.0, 100.0]);
        put(&mut map, b"trigger_changelevel", min, max);
        let (min, max) = ([250.0, -127.0, 0.0], [290.0, -118.0, 60.0]);
        put(&mut map, b"func_rising_button", min, max);
        let button = map.entities.last_mut().unwrap();
        for (name, value) in [
            (b"rises".as_slice(), b"0 0 300".as_slice()),
            (b"rises_for", b"0.5"),
            (b"starts_at", starts_at),
        ] {
            button.set(name, value).unwrap();
        }
        map
    };
    let mut navigator = None;
    let first = explored_with(&mut navigator, &progs, &map(b"1"), 216, Goal::Exit);
    assert!(!first.left);
    navigator.as_mut().unwrap().note_death();
    let second = explored_with(&mut navigator, &progs, &map(b"9999"), 1440, Goal::Exit);
    assert!(second.left);
}

// spec NAV-6.30: a button is under a shelf. A player on the ledge beside it runs at it over the
// shelf and does not touch it. It goes down to the floor and presses the button from there
#[test]
fn an_explorer_presses_a_button_from_where_it_touches_it() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    for (min, max) in [
        ([-110.0, 104.0, 30.0], [-50.0, 128.0, 31.0]),
        ([-50.0, 104.0, 0.0], [0.0, 128.0, 31.0]),
    ] {
        let shelf = Item::Brush(cuboid(min, max, "rock"));
        map.entities[0].items.push(shelf);
    }
    let (min, max) = ([-100.0, 102.0, 0.0], [-60.0, 127.0, 30.0]);
    put(&mut map, b"func_pressed", min, max);
    map.entities[1].set(b"origin", b"-20 111 56").unwrap();
    puts_dull_things(&mut map);
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 480, "{}", explored.frame);
}

/// Puts things to try, which do nothing, along the west wall of the room of `map`.
fn puts_dull_things(map: &mut MapFile) {
    for y in [-120.0, -60.0, 60.0, 100.0] {
        let (min, max) = ([-512.0, y, 0.0], [-500.0, y + 20.0, 60.0]);
        put(map, b"func_dull", min, max);
    }
}

// spec NAV-4.20: a button raises a step out of a pool of lava. A player does not leap on it from the
// shore, since it could only burn there
#[test]
fn an_explorer_does_not_leap_on_a_raised_step_in_lava() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[], None);
    let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -110.0], "*lava1");
    map.entities[0].items.push(Item::Brush(pool));
    let (min, max) = ([60.0, -127.0, -255.0], [160.0, 127.0, -130.0]);
    put(&mut map, b"func_step", min, max);
    stands_long(&mut map);
    let (min, max) = ([-512.0, -20.0, 0.0], [-500.0, 20.0, 60.0]);
    put(&mut map, b"func_pressed", min, max);
    puts_dull_things(&mut map);
    let path = explored(&progs, &map, 2880, Goal::Exit).path;
    let leaps = path.iter().position(|at| at.x() > 20.0);
    assert!(leaps.is_none_or(|frame| frame > 720), "{leaps:?}");
}

// spec NAV-6.27: a player runs once at a door that wants a key, and does not come back to it while it
// has no key, though it tries each other thing again
#[test]
fn an_explorer_leaves_a_locked_door_alone_without_its_key() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (class, comes_back) in [(b"func_locked".as_slice(), false), (b"func_dull", true)] {
        let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
        put(&mut map, class, [-511.0, -20.0, 0.0], [-504.0, 20.0, 100.0]);
        // The other things are at the far end, so it goes to the near end for the door alone.
        for y in [-110.0, 70.0] {
            let (min, max) = ([504.0, y, 0.0], [511.0, y + 40.0, 100.0]);
            put(&mut map, b"func_dull", min, max);
        }
        let path = explored(&progs, &map, 8640, Goal::Exit).path;
        let is_at_door = |at: &Vec3| at.x() < -480.0;
        let stays = path.chunk_by(|a, b| is_at_door(a) == is_at_door(b));
        let visits = stays.filter(|stay| is_at_door(&stay[0])).count();
        assert_eq!(visits > 2, comes_back, "{visits}");
    }
}

// spec NAV-6.3: a player that has an axe alone goes up to such a button and strikes it
#[test]
fn an_explorer_with_an_axe_goes_up_to_the_button() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    put(
        &mut map,
        b"func_shot",
        [-460.0, 110.0, 70.0],
        [-430.0, 127.0, 100.0],
    );
    let mut axe = Entity::new();
    axe.set(b"classname", b"info_axe").unwrap();
    map.push_entity(axe);
    assert!(explored(&progs, &map, 1440, Goal::Exit).left);
}

// spec NAV-6.3, NAV-6.5: a player runs at a door that stays shut, takes the key that lies further
// off, and goes back to the door, which opens now
#[test]
fn an_explorer_goes_back_to_a_door_with_its_key() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"func_locked",
        [-300.0, -127.0, 0.0],
        [-284.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 8.0],
        [510.0, 120.0, 100.0],
    );
    let mut key = Entity::new();
    key.set(b"classname", b"item_key").unwrap();
    key.set(b"origin", b"-480 -100 32").unwrap();
    map.push_entity(key);
    let explored = explored(&progs, &map, 1440, Goal::Exit);
    assert!(explored.left && explored.has_key);
}

// spec NAV-6.5, NAV-6.17: a player runs at a panel that stays shut, and presses two buttons further
// off, the first of which moves it; it goes back to the panel once to see, and not again for the
// second
#[test]
fn an_explorer_goes_back_once_to_what_has_opened() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    for (class, from, to) in [
        (b"func_ajar".as_slice(), -512.0, -500.0),
        (b"func_button", 500.0, 512.0),
    ] {
        put(&mut map, class, [from, -20.0, 0.0], [to, 20.0, 100.0]);
    }
    put(
        &mut map,
        b"func_button",
        [380.0, 110.0, 0.0],
        [420.0, 127.0, 60.0],
    );
    // Later on it walks all over the room, and so against the panel.
    for frames in [750, 950] {
        assert!(
            explored(&progs, &map, frames, Goal::Exit).has_key,
            "{frames}"
        );
    }
}

// spec NAV-6.13: a step that a button raises for half a second, and later for longer, is gone
// before the player is there: it presses the button once more and goes up
#[test]
fn an_explorer_raises_again_a_step_that_has_sunk() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let map = sinking_step();
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 1440, "{}", explored.frame);
}

/// A room with a button at its near end that raises a step for half a second, and later for five,
/// and the way out over that.
fn sinking_step() -> MapFile {
    let mut map = room_map(&[([0.0, 300.0], 0.0), ([300.0, 512.0], 80.0)], None);
    for (class, min, max) in [
        (
            b"func_step".as_slice(),
            [200.0, -128.0, -40.0],
            [300.0, 128.0, 0.0],
        ),
        (b"func_pressed", [-512.0, -20.0, 0.0], [-500.0, 20.0, 60.0]),
        (
            b"trigger_changelevel",
            [420.0, -120.0, 80.0],
            [510.0, 120.0, 140.0],
        ),
    ] {
        put(&mut map, class, min, max);
    }
    map
}

/// Has the step of `map` stand for ten seconds the first time, as the stairs of id's `e2m6` do.
fn stands_long(map: &mut MapFile) {
    let is_step =
        |entity: &&mut Entity| entity.value(b"classname") == Some(b"func_step".as_slice());
    let step = map.entities.iter_mut().find(is_step).unwrap();
    step.set(b"cnt", b"2").unwrap();
}

// spec NAV-6.14: a player goes up on what it has raised before it tries what stands by the way
#[test]
fn an_explorer_goes_up_what_it_has_raised_first() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = sinking_step();
    stands_long(&mut map);
    for y in [-120.0, -60.0, 0.0, 60.0, 100.0] {
        put(
            &mut map,
            b"func_dull",
            [100.0, y, 0.0],
            [110.0, y + 10.0, 60.0],
        );
    }
    let explored = explored(&progs, &map, 2160, Goal::ExploreEverything);
    let up = explored.path.iter().position(|at| at.z() > 60.0);
    assert!(up.is_some_and(|frame| frame < 432), "{up:?}");
}

// spec NAV-6.13: a player takes an item and then presses the button beside it: it is the button
// that raised the step, and that it presses again
#[test]
fn an_explorer_knows_what_it_used_last() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = sinking_step();
    put_item(&mut map, "-440 0 32", "0.1");
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 1440, "{}", explored.frame);
}

// spec NAV-4.21: a player goes round over the bridge at the side of a pit of lava, and does not leap
// over the pit, though that is shorter; without the bridge it leaps
#[test]
fn a_player_goes_over_a_bridge_and_does_not_leap_beside_it() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for has_bridge in [true, false] {
        let mut map = room_map(&[([0.0, 100.0], -200.0), ([100.0, 512.0], 0.0)], None);
        let mut brushes = vec![([0.0, -128.0, -200.0], [100.0, 128.0, -100.0], "*lava1")];
        if has_bridge {
            // The wall makes the way to the bridge longer.
            brushes.push(([-150.0, 30.0, 0.0], [0.0, 40.0, 200.0], "rock"));
            brushes.push(([0.0, 90.0, -300.0], [100.0, 128.0, 0.0], "rock"));
        }
        for (min, max, texture) in brushes {
            let brush = Item::Brush(cuboid(min, max, texture));
            map.entities[0].items.push(brush);
        }
        map.entities[1].set(b"origin", b"-30 -110 32").unwrap();
        let (mut world, nav, moves) = played(&progs, &compiled(&map));
        let (id, to) = (ClientId::FIRST, Vec3::new(130.0, -110.0, 24.0));
        let mut journey = Journey::new(moves.into());
        let mut crosses_at = None;
        for _ in 0..1440 {
            let at = Player::of(&world, &progs, id).unwrap().position;
            if at.x() > 50.0 {
                crosses_at = crosses_at.or(Some(at));
            }
            let level = Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            };
            let Step::Move(command) = journey.step(level, to) else {
                break;
            };
            world.set_command(id, command);
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
        }
        let crosses_at = crosses_at.unwrap();
        assert_eq!(crosses_at.y() > 40.0, has_bridge, "{crosses_at:?}");
    }
}

// spec NAV-4.21: a slab that the player sets off as it comes by stands across the short way for a
// while; the player goes by the other at once
#[test]
fn a_player_goes_round_what_has_risen() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 300.0], 0.0), ([300.0, 512.0], 8.0)], None);
    for (min, max) in [
        ([-300.0, -128.0, 0.0], [-200.0, 128.0, 8.0]),
        ([0.0, 16.0, 0.0], [300.0, 128.0, 8.0]),
    ] {
        let brush = Item::Brush(cuboid(min, max, "rock"));
        map.entities[0].items.push(brush);
    }
    for (class, min, max) in [
        (
            b"trigger_once".as_slice(),
            [-370.0, -128.0, 0.0],
            [-360.0, 128.0, 60.0],
        ),
        (b"func_step", [150.0, -128.0, -24.0], [166.0, 16.0, 16.0]),
        (
            b"trigger_changelevel",
            [420.0, -120.0, 8.0],
            [510.0, 0.0, 60.0],
        ),
    ] {
        put(&mut map, class, min, max);
    }
    stands_long(&mut map);
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    let is_short_way = |at: &&Vec3| at.x() > 60.0 && at.x() < 150.0 && at.y() < 0.0;
    assert!(explored.left);
    assert_eq!(explored.path.iter().filter(is_short_way).count(), 0);
}

/// Where a player is as it takes the first item of `map`, and in what frame.
fn takes_first(map: &MapFile) -> (Vec3, u32) {
    let id = ClientId::FIRST;
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (mut world, nav, _) = played(&progs, &compiled(map));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    for frame in 0..4320 {
        let me = Player::of(&world, &progs, id).unwrap();
        if world.edict_field(&progs, id.edict(), "has_key") != Some(QcValue::Float(0.0)) {
            return (me.position, frame);
        }
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        if let Step::Move(command) = navigator.step(level, Goal::ExploreEverything) {
            world.set_command(id, command);
        }
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    panic!("it takes none");
}

/// Puts an item at `origin` in `map` that is there from the time `comes_at` on, in seconds.
fn put_item(map: &mut MapFile, origin: &str, comes_at: &str) {
    let mut item = Entity::new();
    item.set(b"classname", b"item_late").unwrap();
    item.set(b"origin", origin.as_bytes()).unwrap();
    item.set(b"comes_at", comes_at.as_bytes()).unwrap();
    map.push_entity(item);
}

// spec NAV-6.17: a player goes to where an item has fallen when it sees it there, and not only to
// where it was when it saw it first
#[test]
fn an_explorer_takes_an_item_where_it_has_fallen() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    let mut item = Entity::new();
    item.set(b"classname", b"item_falls").unwrap();
    item.set(b"origin", b"450 100 32").unwrap();
    map.push_entity(item);
    assert!(explored(&progs, &map, 720, Goal::ExploreEverything).has_key);
}

// spec NAV-6.3: a player takes an item that hangs over its middle and that only its head comes to
#[test]
fn an_explorer_takes_an_item_over_its_head() {
    for height in [54, 74, 78] {
        let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
        put_item(&mut map, &format!("450 100 {height}"), "0.1");
        let (_, frame) = takes_first(&map);
        assert!(frame < 720, "{height}: {frame}");
    }
}

// spec NAV-6.21: an item comes to lie nearer to a player than the one that it is on its way to: the
// player goes there first when it lies on its way, and does not turn back for it
#[test]
fn an_explorer_goes_on_to_where_it_set_out_for() {
    let steps = [0.0, 64.0, 128.0, 192.0, 256.0, 320.0, 384.0, 448.0];
    let stairs = steps.map(|from| ([from, from + 64.0], from / 8.0 + 8.0));
    for (late, comes_at, is_first) in [("60 0 40", "3.5", false), ("372 112 96", "3.1", true)] {
        let mut map = room_map(&stairs, None);
        let shelf = cuboid([320.0, 48.0, 48.0], [448.0, 128.0, 64.0], "rock");
        map.entities[0].items.push(Item::Brush(shelf));
        put_item(&mut map, "480 0 96", "0.1");
        put_item(&mut map, late, comes_at);
        let (at, _) = takes_first(&map);
        assert_eq!(at.x() < 440.0, is_first, "{late}: {at:?}");
    }
}

// spec NAV-6.2: a player that presses buttons again that did nothing leaves them for an item that
// it has not seen before, though that lies further off
#[test]
fn an_explorer_goes_to_what_is_new_first() {
    let mut map = room_map(&[([0.0, 512.0], 8.0)], None);
    for x in [-340.0, -270.0, -200.0, -130.0] {
        let (min, max) = ([x, 110.0, 0.0], [x + 20.0, 127.0, 60.0]);
        put(&mut map, b"func_dull", min, max);
    }
    put_item(&mut map, "480 0 40", "30");
    let (_, frame) = takes_first(&map);
    assert!(frame < 2400, "{frame}");
}

// spec NAV-6.2: a player goes to a floor that it has only seen, and finds the item behind a wall
// there, before it presses again the buttons that did nothing
#[test]
fn an_explorer_goes_to_a_floor_it_has_seen_before_it_tries_again() {
    let mut map = room_map(&[([0.0, 440.0], 8.0), ([440.0, 512.0], 16.0)], None);
    for x in [-340.0, -270.0, -200.0, -130.0] {
        let (min, max) = ([x, 110.0, 0.0], [x + 20.0, 127.0, 60.0]);
        put(&mut map, b"func_dull", min, max);
    }
    for (class, min, max) in [
        (
            b"func_pressed".as_slice(),
            [-420.0, 110.0, 0.0],
            [-380.0, 127.0, 60.0],
        ),
        (b"func_wall", [420.0, -127.0, 8.0], [430.0, -20.0, 120.0]),
        (b"func_door", [-500.0, -127.0, 0.0], [-480.0, -90.0, 60.0]),
    ] {
        put(&mut map, class, min, max);
    }
    put_item(&mut map, "480 -100 48", "0.1");
    let (_, frame) = takes_first(&map);
    assert!(frame < 1400, "{frame}");
}

// spec NAV-6.3: a block that a button has sunk for five seconds is there to go over, and not to
// press, as it could be where it rests
#[test]
fn an_explorer_does_not_press_what_has_been_set_off() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 300.0], 0.0), ([300.0, 512.0], 32.0)], None);
    for (class, min, max) in [
        (
            b"func_block".as_slice(),
            [200.0, -128.0, 0.0],
            [300.0, 128.0, 56.0],
        ),
        (b"func_pressed", [-420.0, 110.0, 0.0], [-380.0, 127.0, 60.0]),
    ] {
        put(&mut map, class, min, max);
    }
    put_item(&mut map, "460 0 64", "0.1");
    let explored = explored(&progs, &map, 396, Goal::ExploreEverything);
    assert!(explored.has_key);
}

// spec NAV-6.4: a player that uses each thing once presses a button at the other end of a floor
// that takes longer to run over than it runs against the button, and has the key behind the door
// that this opens
#[test]
fn an_explorer_runs_far_to_a_button() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    for (class, from, to) in [
        (b"func_door".as_slice(), -440.0, -424.0),
        (b"func_pressed", 500.0, 512.0),
    ] {
        put(&mut map, class, [from, -127.0, 0.0], [to, 127.0, 200.0]);
    }
    let mut key = Entity::new();
    key.set(b"classname", b"item_key").unwrap();
    key.set(b"origin", b"-480 0 32").unwrap();
    map.push_entity(key);
    assert!(explored(&progs, &map, 1440, Goal::Explore).has_key);
}

// spec NAV-6.4: a player presses a button that is flush with a wall at its first try, from before
// its middle: elsewhere the wall stops the player, and the button is never touched
#[test]
fn an_explorer_presses_a_button_flush_with_a_wall() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for wide in [36.0, 40.0, 48.0] {
        for from in [-440.0, -300.0, -200.0, -120.0] {
            let mut map = shut_room();
            let walls = [[-512.0, from], [from + wide, -1.0]]
                .map(|[from, to]| cuboid([from, 100.0, 0.0], [to, 128.0, 256.0], "rock"));
            map.entities[0]
                .items
                .extend(walls.into_iter().map(Item::Brush));
            let (min, max) = ([from, 100.0, 0.0], [from + wide, 127.0, 60.0]);
            put(&mut map, b"func_pressed", min, max);
            let explored = explored(&progs, &map, 1440, Goal::Exit);
            let what = format!("{wide} wide at {from}: {}", explored.frame);
            assert!(explored.left && explored.frame < 400, "{what}");
        }
    }
}

// spec NAV-6.4: a player goes round a wall that stands before the button that it is to press
#[test]
fn an_explorer_goes_round_what_stands_before_a_button() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    for (class, min, max) in [
        (
            b"func_wall".as_slice(),
            [-300.0, -60.0, 0.0],
            [-284.0, 60.0, 40.0],
        ),
        (b"func_pressed", [-200.0, -20.0, 0.0], [-180.0, 20.0, 60.0]),
    ] {
        put(&mut map, class, min, max);
    }
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    assert!(explored.left && explored.frame < 720, "{}", explored.frame);
}

// spec NAV-6.4: a player that has pressed a button that opens the door only once it is in, half a
// second later, is still there when it does
#[test]
fn an_explorer_waits_until_a_button_is_in() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    let button = [-420.0, 110.0, 0.0];
    put(&mut map, b"func_slow_button", button, [-380.0, 127.0, 60.0]);
    let id = ClientId::FIRST;
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let is_moving = |world: &World, class: &[u8]| {
        let bodies = world.bodies(&progs);
        let body = bodies.iter().find(|body| body.classname == class).unwrap();
        !body.velocity.is_zero()
    };
    let mut pressed_at = None;
    for _ in 0..1440 {
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let me = Player::of(&world, &progs, id).unwrap();
        if pressed_at.is_none() && is_moving(&world, b"func_slow_button") {
            pressed_at = Some(me.position);
        }
        if is_moving(&world, b"func_door") {
            let moved = (me.position - pressed_at.unwrap()).length();
            assert!(moved < 32.0, "{moved}");
            return;
        }
        let Step::Move(command) = navigator.step(level, Goal::Exit) else {
            panic!("no way at {}", world.time());
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    panic!("the door has not opened");
}

// spec NAV-6.5, NAV-6.12: a player with a key that stays where it lies goes back to the door with
// it; it dies on the way there, and fetches the key again
#[test]
fn an_explorer_that_dies_fetches_its_key_again() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    for (class, from, to) in [
        (b"func_locked".as_slice(), -300.0, -284.0),
        (b"trigger_hurt", -340.0, -330.0),
        (b"trigger_changelevel", 480.0, 510.0),
    ] {
        put(&mut map, class, [from, -127.0, 8.0], [to, 127.0, 200.0]);
    }
    let mut key = Entity::new();
    key.set(b"classname", b"item_shared").unwrap();
    key.set(b"origin", b"-480 -100 32").unwrap();
    map.push_entity(key);
    // It has been past the door, and one that only looks about does not come by the key on its
    // rounds.
    let explored = explored(&progs, &map, 1440, Goal::Explore);
    assert!(explored.known[1] > 1 && explored.has_key);
}

// spec NAV-6.14: a player that dies fetches the key of the door first, before the other items
#[test]
fn an_explorer_that_dies_fetches_the_key_first() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 40.0], 0.0), ([40.0, 512.0], 8.0)], None);
    for (class, from, to) in [
        (b"func_locked".as_slice(), -300.0, -284.0),
        (b"trigger_hurt", -340.0, -330.0),
        (b"trigger_changelevel", 480.0, 510.0),
    ] {
        put(&mut map, class, [from, -127.0, 8.0], [to, 127.0, 200.0]);
    }
    for (class, origin) in [
        (b"item_shared".as_slice(), b"-480 -100 32".as_slice()),
        (b"item_dull", b"-380 100 32"),
        (b"item_dull", b"-370 -100 32"),
        (b"item_dull", b"-420 100 32"),
        (b"item_dull", b"-420 -40 32"),
    ] {
        let mut item = Entity::new();
        item.set(b"classname", class).unwrap();
        item.set(b"origin", origin).unwrap();
        map.push_entity(item);
    }
    let explored = explored(&progs, &map, 7200, Goal::Exit);
    // For up to 1.5 seconds of these it is dead (BOT-3.6).
    assert!(explored.left && explored.frame < 708, "{}", explored.frame);
}

// spec NAV-6.3: a player runs over an item that lies still, and goes after none that flies about,
// as a ball of lava does
#[test]
fn an_explorer_takes_what_lies_still_and_not_what_flies() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (class, is_had) in [(b"item_key".as_slice(), true), (b"item_flies", false)] {
        let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
        let mut item = Entity::new();
        item.set(b"classname", class).unwrap();
        item.set(b"origin", b"100 -50 32").unwrap();
        map.push_entity(item);
        let explored = explored(&progs, &map, 720, Goal::Explore);
        assert_eq!(explored.has_key, is_had);
    }
}

// spec NAV-6.2, NAV-6.6: a player with nothing else to go to walks all over a room, and so crosses
// the trigger in its corner, which it does not see and which opens the door
#[test]
fn an_explorer_walks_all_over_a_room() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shut_room();
    put(
        &mut map,
        b"trigger_once",
        [-508.0, 80.0, 0.0],
        [-470.0, 124.0, 60.0],
    );
    assert!(explored(&progs, &map, 2880, Goal::Exit).left);
}

// spec NAV-6.6: a player that looks for the way out crosses a pool of over 100 places without a swim
// to each, and is out of it in 20 seconds
#[test]
fn an_explorer_does_not_swim_to_each_part_of_a_pool() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([384.0, 512.0], 0.0)], None);
    add_pool(&mut map, 384.0);
    let path = explored(&progs, &map, 2880, Goal::Exit).path;
    let across = path.iter().position(|at| at.x() > 376.0 && at.z() > 0.0);
    assert!(across.is_some_and(|frame| frame < 1440), "{across:?}");
}

// spec NAV-6.6: a trigger in the corner of a pool, which a player only swims by at first, opens the
// door to the way out once the player has nothing else left to try
#[test]
fn an_explorer_goes_over_the_water_it_swam_by_last() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([384.0, 512.0], 0.0)], None);
    add_pool(&mut map, 384.0);
    for (class, min, max) in [
        (
            b"trigger_once".as_slice(),
            [2.0, -126.0, -254.0],
            [50.0, -84.0, -200.0],
        ),
        (b"func_door", [440.0, -127.0, 0.0], [450.0, 127.0, 200.0]),
        (
            b"trigger_changelevel",
            [470.0, -120.0, 0.0],
            [510.0, 120.0, 100.0],
        ),
    ] {
        put(&mut map, class, min, max);
    }
    assert!(explored(&progs, &map, 14400, Goal::Exit).left);
}

// spec NAV-4.5, NAV-6.4: a player stands on a plate it has never seen move, is taken up to a floor
// that nothing else leads to, and leaves by the way out there
#[test]
fn an_explorer_finds_where_a_lift_goes() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 128.0], -16.0), ([128.0, 512.0], 160.0)], None);
    put(
        &mut map,
        b"func_plat",
        [2.0, -126.0, -16.0],
        [126.0, 126.0, 0.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [400.0, -120.0, 160.0],
        [510.0, 120.0, 250.0],
    );
    assert!(explored(&progs, &map, 2880, Goal::Exit).left);
}

// spec NAV-6.32: a lift that turns back on its way up has done nothing yet, so a player that has
// taken an item since goes back to it, and is taken up to the way out
#[test]
fn an_explorer_goes_back_to_a_lift_that_was_stopped() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 128.0], 0.0), ([128.0, 512.0], 160.0)], None);
    // Small, so that the player does not come over it again as it looks at every part of the floor.
    for (class, min, max) in [
        (
            b"func_slab".as_slice(),
            [66.0, -30.0, 0.0],
            [126.0, 30.0, 8.0],
        ),
        (
            b"trigger_held_middle",
            [91.0, -5.0, 8.0],
            [101.0, 5.0, 48.0],
        ),
        (
            b"trigger_changelevel",
            [400.0, -120.0, 160.0],
            [510.0, 120.0, 250.0],
        ),
    ] {
        put(&mut map, class, min, max);
    }
    put_item(&mut map, "-480 -100 32", "40");
    assert!(explored(&progs, &map, 5760, Goal::Exit).left);
}

// spec NAV-6.4: a player that stands on a lift goes to the middle of it, as a lift of the game's
// goes up only when it is touched there
#[test]
fn an_explorer_stands_in_the_middle_of_a_lift() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 300.0], -16.0), ([300.0, 512.0], 160.0)], None);
    put(
        &mut map,
        b"func_slab",
        [2.0, -126.0, -16.0],
        [298.0, 126.0, 0.0],
    );
    put(
        &mut map,
        b"trigger_middle",
        [140.0, -10.0, 0.0],
        [160.0, 10.0, 40.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [400.0, -120.0, 160.0],
        [510.0, 120.0, 250.0],
    );
    let explored = explored(&progs, &map, 1440, Goal::Exit);
    assert!(explored.left && explored.frame < 360, "{}", explored.frame);
}

// spec NAV-4.4, BOT-4.28: a bot under a press that knocks it ten times a second, between four
// walls, goes on with what it tries, and is trapped once it has tried it all
#[test]
fn a_bot_that_is_knocked_goes_on_trying() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    let floor = cuboid([-418.0, -18.0, 0.0], [-382.0, 18.0, 8.0], "rock");
    map.entities[0].items.push(Item::Brush(floor));
    let blocks: [([f64; 3], [f64; 3]); 4] = [
        ([-434.0, -34.0, 0.0], [-418.0, 34.0, 200.0]),
        ([-382.0, -34.0, 0.0], [-366.0, 34.0, 200.0]),
        ([-418.0, -34.0, 0.0], [-382.0, -18.0, 200.0]),
        ([-418.0, 18.0, 0.0], [-382.0, 34.0, 200.0]),
    ];
    for (min, max) in blocks {
        put(&mut map, b"func_wall", min, max);
    }
    put(
        &mut map,
        b"func_press",
        [-417.0, -17.0, 90.0],
        [-383.0, 17.0, 120.0],
    );
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut mind = Mind::new(ClientId::FIRST, Skill::Hard, 1).with_purpose(Purpose::Leave);
    assert!(trapped_at(&mut world, &nav, &progs, &mut mind, 100.0).is_some());
}

// spec NAV-6.7: a player goes into a teleporter that leads where it has been once it has nothing
// else left, as what it touches on the way in may open a door
#[test]
fn an_explorer_goes_by_a_teleporter_for_what_lies_before_it() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
    let step = cuboid([-500.0, 100.0, 0.0], [-300.0, 128.0, 8.0], "rock");
    map.entities[0].items.push(Item::Brush(step));
    for class in [b"trigger_once".as_slice(), b"trigger_teleport"] {
        put(&mut map, class, [-500.0, 100.0, 8.0], [-300.0, 127.0, 80.0]);
    }
    put(
        &mut map,
        b"func_door",
        [400.0, -127.0, 16.0],
        [410.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [470.0, -120.0, 16.0],
        [510.0, 120.0, 100.0],
    );
    let mut to = Entity::new();
    to.set(b"classname", b"info_teleport_destination").unwrap();
    to.set(b"origin", b"200 0 48").unwrap();
    map.push_entity(to);
    assert!(explored(&progs, &map, 14_400, Goal::Exit).left);
}

/// A pool 240 units deep with a lift in it whose top is at `top` at rest, and a ledge by it over
/// the water.
fn pool_with(liquid: &str, lift: &[u8], top: f64) -> MapFile {
    let mut map = room_map(&[], None);
    for (min, max, texture) in [
        ([0.0, -128.0, -256.0], [340.0, 128.0, -16.0], liquid),
        ([340.0, -128.0, -256.0], [512.0, 128.0, 100.0], "rock"),
    ] {
        let brush = cuboid(min, max, texture);
        map.entities[0].items.push(Item::Brush(brush));
    }
    put(
        &mut map,
        lift,
        [180.0, -64.0, top - 16.0],
        [320.0, 64.0, top],
    );
    map
}

// spec NAV-5.10: a player knows a ride up from where a lift rests under water, and from where one
// that rests in the floor of a pool comes out of that, and waits there for it
#[test]
fn a_player_rides_a_lift_up_out_of_water() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    for top in [-60.0, -260.0] {
        let (mut world, nav, moves) = played(
            &progs,
            &compiled(&pool_with("*water1", b"func_paternoster", top)),
        );
        let mut journey = Journey::new(moves.into());
        let ledge = Vec3::new(440.0, 0.0, 124.0);
        // It sees the lift at both of its rests first.
        for _ in 0..1440 {
            let _ = journey.step(
                Level {
                    map: &nav,
                    world: &world,
                    progs: &progs,
                    id,
                },
                Vec3::new(-400.0, 0.0, 24.0),
            );
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
        }
        // A ride that it misses it tries again later.
        let has_come = (0..4320).any(|_| {
            let step = journey.step(
                Level {
                    map: &nav,
                    world: &world,
                    progs: &progs,
                    id,
                },
                ledge,
            );
            let command = match &step {
                Step::Move(command) => *command,
                Step::Arrived | Step::NoRoute => UserCmd::default(),
            };
            world.set_command(id, command);
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
            step == Step::Arrived
        });
        let at = Player::of(&world, &progs, id).unwrap().position;
        assert!(has_come, "{top}: {at:?}");
    }
}

// spec NAV-5.11: a floor that slides away as soon as the player is on it is run over, and jumped
// off before its end, where it has gone from under the player by then
#[test]
fn a_player_jumps_off_a_floor_that_slides_away() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([300.0, 512.0], 0.0)], None);
    put(
        &mut map,
        b"func_slides",
        [0.0, -128.0, -16.0],
        [300.0, 128.0, 0.0],
    );
    let to = Vec3::new(440.0, 0.0, 24.0);
    let (end, at) = travelled(&progs, &compiled(&map), to, 1440);
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

// spec NAV-6.3: a player comes down on to a lift under water that it has not seen move, to see
// where that goes
#[test]
fn an_explorer_stands_on_a_lift_under_water() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    // In the floor of the pool, under all the water's places, so that it is not touched by chance.
    let mut map = pool_with("*water1", b"func_slab", -256.0);
    let slab = map.entities.last_mut().unwrap();
    slab.set(b"rises_for", b"1.2").unwrap();
    put(
        &mut map,
        b"trigger_middle",
        [240.0, -10.0, -256.0],
        [260.0, 10.0, -255.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [440.0, -120.0, 100.0],
        [510.0, 120.0, 200.0],
    );
    let explored = explored(&progs, &map, 4320, Goal::Exit);
    assert!(explored.left && explored.frame < 1440, "{}", explored.frame);
}

// spec NAV-6.16: a teleporter whose destination moves leads out of the level only now and then, as
// the one at the end of id's `end` does, and the player goes into it when it does
#[test]
fn an_explorer_waits_for_a_teleporter_to_lead_out() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    for (class, min, max) in [
        (
            b"trigger_teleport".as_slice(),
            [-500.0, 108.0, 0.0],
            [-300.0, 127.0, 80.0],
        ),
        (b"func_wall", [400.0, -127.0, 0.0], [410.0, 127.0, 200.0]),
        (
            b"trigger_changelevel",
            [420.0, -120.0, 0.0],
            [510.0, 120.0, 100.0],
        ),
    ] {
        put(&mut map, class, min, max);
    }
    let mut to = Entity::new();
    to.set(b"classname", b"moving_destination").unwrap();
    to.set(b"origin", b"200 0 48").unwrap();
    map.push_entity(to);
    assert!(explored(&progs, &map, 14_400, Goal::Exit).left);
}

// spec NAV-6.19: a point over a lift is one to go to once the player has seen the lift there, also
// while the lift is away; one higher up never is
#[test]
fn a_point_over_a_lift_is_a_place_though_the_lift_is_away() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let (mut world, nav, _) = played(&progs, &lift_room());
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let over_the_top = Vec3::new(64.0, 0.0, 190.0);
    let (mut has_seen_it, mut was_away) = (false, false);
    for _ in 0..1440 {
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        navigator.look(level);
        let is_place = navigator.is_place(level, over_the_top);
        assert!(is_place || !has_seen_it, "forgotten at {}", world.time());
        assert!(!navigator.is_place(level, over_the_top + Vec3::new(0.0, 0.0, 200.0)));
        let is_there = navigator
            .places_on_moving_entities(level)
            .any(|at| (at - over_the_top).length() < 16.0);
        has_seen_it |= is_there;
        was_away |= has_seen_it && !is_there;
        world.frame(&progs, FRAME).unwrap();
    }
    assert!(has_seen_it && was_away);
}

// spec NAV-6.7: a player in a room with nothing in it that leads out says so once it has been all
// over it
#[test]
fn an_explorer_with_no_way_out_says_so() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let (mut world, nav, _) = played(&progs, &room(&[([0.0, 512.0], 0.0)]));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let mut last = None;
    for _ in 0..4320 {
        let Step::Move(command) = navigator.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            Goal::Exit,
        ) else {
            last = Some(navigator.known().1);
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    let been = last.unwrap();
    assert!(
        been >= 60,
        "16 by 4 squares, but for some by the walls: {been}"
    );
}

/// A room with the way out at its end, and a lift under the player that takes it up against a
/// block, with `walls` around it.
fn jammed_lift(walls: &[[[f64; 3]; 2]]) -> MapFile {
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 0.0],
        [510.0, 120.0, 100.0],
    );
    put(
        &mut map,
        b"func_wall",
        [-440.0, -40.0, 84.0],
        [-360.0, 40.0, 120.0],
    );
    for &[min, max] in walls {
        put(&mut map, b"func_wall", min, max);
    }
    let mut lift = Entity::new();
    lift.set(b"classname", b"func_rises").unwrap();
    lift.set(b"rises", b"0 0 100").unwrap();
    let plate = cuboid([-440.0, -40.0, 0.0], [-360.0, 40.0, 8.0], "rock");
    lift.items.push(Item::Brush(plate));
    map.push_entity(lift);
    map
}

// spec NAV-5.9: a player that a lift holds against a block gets off it
#[test]
fn a_player_gets_off_a_lift_that_is_stuck() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    assert!(explored(&progs, &jammed_lift(&[]), 1440, Goal::Exit).left);
}

/// How long bot `mind` with `health` left plays until it is trapped, or for a frame when it is
/// dead; `None` when it has left, or is not within five minutes.
fn trapped_at(
    world: &mut World,
    nav: &LevelMap,
    progs: &Progs<'_>,
    mind: &mut Mind,
    health: f32,
) -> Option<f64> {
    let id = mind.id();
    let began = world.time();
    while world.time() - began < 300.0 {
        let mut bodies = world.bodies(progs);
        for me in bodies.iter_mut().filter(|body| body.number == id.edict()) {
            me.deadflag = if health > 0.0 { 0.0 } else { 2.0 };
        }
        let me = bodies.iter().find(|b| b.number == id.edict())?;
        if me.solid < 1.0 {
            return None;
        }
        let view = View {
            me,
            bodies: &bodies,
            collision: world.collision(),
            seen: &[],
            mode: Mode::of(world),
            time: world.time(),
            frametime: FRAME,
        };
        let command = mind.decide(
            &view,
            &Weapons::id(),
            Some(Level {
                map: nav,
                world,
                progs,
                id,
            }),
        );
        if mind.is_stuck() || health <= 0.0 {
            return Some(world.time() - began);
        }
        world.set_command(id, command);
        world.frame(progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    None
}

// spec NAV-5.9, BOT-4.28: a bot that a lift holds against a block between four walls is trapped
#[test]
fn a_bot_on_a_lift_that_is_stuck_between_walls_is_trapped() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let walls = [
        [[-456.0, -56.0, 0.0], [-440.0, 56.0, 200.0]],
        [[-360.0, -56.0, 0.0], [-344.0, 56.0, 200.0]],
        [[-440.0, -56.0, 0.0], [-360.0, -40.0, 200.0]],
        [[-440.0, 40.0, 0.0], [-360.0, 56.0, 200.0]],
    ];
    let (mut world, nav, _) = played(&progs, &compiled(&jammed_lift(&walls)));
    let mut mind = Mind::new(ClientId::FIRST, Skill::Hard, 1).with_purpose(Purpose::Leave);
    let at = trapped_at(&mut world, &nav, &progs, &mut mind, 100.0).unwrap();
    assert!((120.0..200.0).contains(&at), "{at}");
}

// spec NAV-4.15, BOT-6.8: a bot on its way out stops for a foe that it comes to see, shoots at it for
// four seconds in vain, and then goes on and leaves
#[test]
fn a_bot_stops_on_its_way_for_a_foe() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    let exit = b"trigger_changelevel";
    put(&mut map, exit, [480.0, -120.0, 0.0], [510.0, 120.0, 100.0]);
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut mind = Mind::new(id, Skill::Hard, 1).with_purpose(Purpose::Leave);
    let (mut stood, mut shots, mut has_left) = (0.0, 0, false);
    while world.time() < 30.0 && !has_left {
        let mut bodies = world.bodies(&progs);
        let mut me = bodies.iter().find(|b| b.number == 1).unwrap().clone();
        // `IT_SHOTGUN`, in hand and with shells.
        (me.items, me.weapon, me.ammo[0]) = (1.0, 1.0, 25.0);
        let foe = Body {
            number: bodies.len() + 1,
            origin: Vec3::new(400.0, 100.0, 24.0),
            ..me.clone()
        };
        let seen = if me.origin.x() > -200.0 {
            vec![foe.number]
        } else {
            Vec::new()
        };
        bodies.push(foe);
        let view = View {
            me: &me,
            bodies: &bodies,
            collision: world.collision(),
            seen: &seen,
            mode: Mode::of(&world),
            time: world.time(),
            frametime: FRAME,
        };
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let command = mind.decide(&view, &Weapons::id(), Some(level));
        if !seen.is_empty() && command.forward == 0.0 && command.side == 0.0 {
            stood += FRAME;
            shots += u16::from(command.buttons & 1);
        }
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
        let bodies = world.bodies(&progs);
        has_left = bodies.iter().any(|b| b.number == 1 && b.solid < 1.0);
    }
    assert!(has_left);
    assert!((3.9..4.2).contains(&stood), "{stood}");
    assert!(shots > 100, "{shots}");
}

// spec NAV-4.15: a player that stops runs against the way it slides, and it does not stop in lava or
// slime that only covers its feet
#[test]
fn a_player_that_stops_brakes_and_does_not_stop_in_lava() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    for (liquid, can_stop) in [
        (None, true),
        (Some("*slime0"), false),
        (Some("*lava1"), false),
    ] {
        let mut map = room_map(&[([0.0, 512.0], -16.0)], None);
        if let Some(liquid) = liquid {
            let pool = cuboid([0.0, -128.0, -16.0], [512.0, 128.0, -2.0], liquid);
            map.entities[0].items.push(Item::Brush(pool));
        }
        let (mut world, nav, _) = played(&progs, &compiled(&map));
        let values = [
            ("origin", [40.0, 0.0, 8.0]),
            ("velocity", [0.0, 200.0, 0.0]),
        ];
        for (field, value) in values {
            let value = QcValue::Vector(value);
            world
                .set_field_value(&progs, id.edict(), field, &value)
                .unwrap();
        }
        let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let command = navigator.stop(level);
        assert_eq!(command.is_some(), can_stop, "{liquid:?}");
        if let Some(command) = command {
            assert_eq!(command.angles[1], -90.0);
            assert!(command.forward > 100.0, "{command:?}");
        }
    }
}

// spec NAV-3.16: a player at the edge of a pool of lava does not leap over it when it is too slow to
// come over. It leaps at full speed, over water, and where the far side is near
#[test]
fn a_player_does_not_leap_over_lava_too_slowly() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    for (liquid, speed, end, leaps) in [
        ("*lava1", 320.0, 200.0, true),
        ("*lava1", 100.0, 200.0, false),
        ("*water1", 100.0, 200.0, true),
        ("*lava1", 100.0, 80.0, true),
    ] {
        let mut map = room_map(&[], None);
        let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        let (mut world, nav, moves) = played(&progs, &compiled(&map));
        for (field, value) in [
            ("origin", [10.0, 0.0, 24.0]),
            ("velocity", [speed, 0.0, 0.0]),
        ] {
            let value = QcValue::Vector(value);
            world
                .set_field_value(&progs, id.edict(), field, &value)
                .unwrap();
        }
        let leap = Reachability {
            travel_type: TravelType::Leap,
            start: Vec3::new(-30.0, 0.0, 24.0),
            end: Vec3::new(end, 0.0, 24.0),
            takeoff: 40.0,
            ..moves[0]
        };
        let things = MovingEntities::default();
        let scene = scene(&nav.areas, &things, &world, &progs);
        let me = Player::of(&world, &progs, id).unwrap();
        let command = TravelState::new(leap).command(&scene, &me);
        assert_eq!(
            command.buttons != 0,
            leaps,
            "{liquid} {speed} {end} {command:?}"
        );
    }
}

// spec NAV-3.15: a player runs to the start of a move that lies beside a pool of lava and leads along
// it. It brakes in time not to slide into the lava. It does not beside water, nor when the move leads
// over the lava
#[test]
fn a_player_brakes_on_its_way_to_a_start_beside_lava() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    for (liquid, end, brakes) in [
        ("*lava1", [14.0, 100.0, 24.0], true),
        ("*water1", [14.0, 100.0, 24.0], false),
        ("*lava1", [150.0, 0.0, 24.0], false),
    ] {
        let mut map = room_map(&[], None);
        let pool = cuboid([0.0, -128.0, -256.0], [512.0, 128.0, -16.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        let (mut world, nav, moves) = played(&progs, &compiled(&map));
        for (field, value) in [
            ("origin", [4.0, 0.0, 24.0]),
            ("velocity", [320.0, 0.0, 0.0]),
        ] {
            let value = QcValue::Vector(value);
            world
                .set_field_value(&progs, id.edict(), field, &value)
                .unwrap();
        }
        let leap = Reachability {
            travel_type: TravelType::Leap,
            start: Vec3::new(14.0, 0.0, 24.0),
            end: Vec3::from(end),
            takeoff: 8.0,
            ..moves[0]
        };
        let things = MovingEntities::default();
        let scene = scene(&nav.areas, &things, &world, &progs);
        let me = Player::of(&world, &progs, id).unwrap();
        let command = TravelState::from_floor(leap).command(&scene, &me);
        let goes_back = command.angles[1].abs() > 170.0;
        assert_eq!(goes_back, brakes, "{liquid} {end:?} {command:?}");
    }
}

// spec NAV-4.26: a player that runs at an edge does not stop when it would slide over the edge as it
// brakes. A step down is no such edge
#[test]
fn a_player_does_not_stop_where_it_would_slide_over_an_edge() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    for (floor, x, can_stop) in [
        (-100.0, 8.0, false),
        (-100.0, -60.0, true),
        (-16.0, 8.0, true),
    ] {
        let map = room_map(&[([0.0, 512.0], floor)], None);
        let (mut world, nav, _) = played(&progs, &compiled(&map));
        for (field, value) in [("origin", [x, 0.0, 24.0]), ("velocity", [320.0, 0.0, 0.0])] {
            let value = QcValue::Vector(value);
            world
                .set_field_value(&progs, id.edict(), field, &value)
                .unwrap();
        }
        let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        assert_eq!(navigator.stop(level).is_some(), can_stop, "{floor} {x}");
    }
}

// spec BOT-7.4, PHYS-9.2, PHYS-9.6: the ways that a body gives for the angles of a move are those in
// which the server sets the player off
#[test]
fn a_move_goes_the_ways_that_a_body_gives() {
    // The server drops what is under 0.1 of a speed along an axis (PHYS-6.2).
    const SLACK: f32 = 0.005;
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let map = room_map(&[([0.0, 512.0], 0.0)], None);
    let (world, ..) = played(&progs, &compiled(&map));
    for n in 0..40_u16 {
        let command = UserCmd {
            angles: [f32::from(4 * n) - 80.0, f32::from(9 * n) + 0.9, 0.0],
            forward: 200.0,
            side: f32::from(10 * n) - 200.0,
            ..UserCmd::default()
        };
        let mut world = world.copy_to_try();
        let me = |world: &World| {
            let bodies = world.bodies(&progs);
            bodies.into_iter().find(|b| b.number == 1).unwrap()
        };
        let (forward, right) = me(&world).move_vectors(command.angles);
        let way = (forward * command.forward + right * command.side).normalize();
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        let gone = me(&world).velocity.with_z(0.0).normalize();
        assert!(
            (way.0 - gone.0).length() < SLACK,
            "{command:?} {way:?} {gone:?}"
        );
    }
}

// spec NAV-6.7, BOT-4.28: a bot shut in with a door that never opens tries it again for two minutes
// and is trapped then; it tries for two minutes more once it has asked for a `kill`, which shows it
// no death
#[test]
fn a_bot_with_no_way_out_is_trapped() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let mut map = shut_room();
    put(
        &mut map,
        b"func_dull",
        [-60.0, 100.0, 0.0],
        [-30.0, 127.0, 60.0],
    );
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut mind = Mind::new(id, Skill::Hard, 1).with_purpose(Purpose::Leave);
    let first = trapped_at(&mut world, &nav, &progs, &mut mind, 100.0).unwrap();
    assert!((120.0..200.0).contains(&first), "{first}");
    let again = trapped_at(&mut world, &nav, &progs, &mut mind, 100.0).unwrap();
    assert!((120.0..200.0).contains(&again), "{again}");
}

// spec NAV-6.12, BOT-4.28: a bot goes down a pit to a wall that does nothing, and is trapped there;
// it begins again and does not go back to it, but walks all over the floor and so crosses what
// opens the door
#[test]
fn a_bot_that_was_trapped_does_not_go_back() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], -200.0)], None);
    for (class, min, max) in [
        (
            b"func_dull".as_slice(),
            [500.0, -20.0, -200.0],
            [512.0, 20.0, -100.0],
        ),
        (b"func_dull", [-60.0, -127.0, 0.0], [-40.0, -110.0, 60.0]),
        (b"func_dull", [-200.0, -127.0, 0.0], [-180.0, -110.0, 60.0]),
        (b"func_door", [-470.0, -127.0, 0.0], [-460.0, 127.0, 200.0]),
        (
            b"trigger_changelevel",
            [-511.0, -120.0, 0.0],
            [-490.0, 120.0, 100.0],
        ),
        (b"trigger_once", [-440.0, 80.0, 0.0], [-390.0, 124.0, 60.0]),
    ] {
        put(&mut map, class, min, max);
    }
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut mind = Mind::new(ClientId::FIRST, Skill::Hard, 1).with_purpose(Purpose::Leave);
    assert!(trapped_at(&mut world, &nav, &progs, &mut mind, 100.0).is_some());
    world.client_command(ClientId::FIRST, "kill");
    world.frame(&progs, FRAME).unwrap();
    let began = world.time();
    assert!(trapped_at(&mut world, &nav, &progs, &mut mind, 100.0).is_none());
    let bodies = world.bodies(&progs);
    let me = bodies.iter().find(|body| body.number == 1).unwrap();
    assert!(me.solid < 1.0, "{:?}", me.origin);
    let took = world.time() - began;
    // It may run at the shut door for some points behind it first, for two seconds each.
    assert!(took < 12.0, "{took}");
}

// spec NAV-6.29: a bot on the dry side of a pit goes on through the lava beside it, and dies. It
// begins again, and crosses what opens the door. It does not go back for the item in the pit, which it
// never got
#[test]
fn a_bot_that_died_in_lava_does_not_go_back() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 200.0], -200.0)], None);
    let pool = cuboid([200.0, -128.0, -256.0], [512.0, 128.0, -216.0], "*lava1");
    map.entities[0].items.push(Item::Brush(pool));
    for (class, min, max) in [
        (
            b"func_dull".as_slice(),
            [-60.0, -127.0, 0.0],
            [-40.0, -110.0, 60.0],
        ),
        (b"func_door", [-470.0, -127.0, 0.0], [-460.0, 127.0, 200.0]),
        (
            b"trigger_changelevel",
            [-511.0, -120.0, 0.0],
            [-490.0, 120.0, 100.0],
        ),
        (b"trigger_once", [-440.0, 80.0, 0.0], [-390.0, 124.0, 60.0]),
    ] {
        put(&mut map, class, min, max);
    }
    let mut item = Entity::new();
    item.set(b"classname", b"item_dull").unwrap();
    item.set(b"origin", b"120 100 -175").unwrap();
    map.push_entity(item);
    let first = explored(&progs, &map, 7200, Goal::Exit).path;
    let burns = first.iter().position(|at| at.x() > 220.0).unwrap();
    let mut navigator = None;
    let frames = u32::try_from(burns).unwrap();
    explored_with(&mut navigator, &progs, &map, frames, Goal::Exit);
    navigator.as_mut().unwrap().note_death();
    let second = explored_with(&mut navigator, &progs, &map, 7200, Goal::Exit);
    let goes_back = second.path.iter().any(|at| at.x() > 20.0);
    assert!(second.left && !goes_back);
}

// spec NAV-6.3: a player finds where to touch a thing under a low ceiling, which only one of the
// heights between the floor and the ceiling is free at
#[test]
fn an_explorer_goes_through_a_teleporter_in_a_low_passage() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    let ceiling = cuboid([0.0, -128.0, 74.0], [512.0, 128.0, 256.0], "rock");
    map.entities[0].items.push(Item::Brush(ceiling));
    put(
        &mut map,
        b"func_door",
        [-450.0, -127.0, 0.0],
        [-440.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [-511.0, -120.0, 0.0],
        [-490.0, 120.0, 100.0],
    );
    put(
        &mut map,
        b"trigger_teleport",
        [490.0, -15.0, 33.0],
        [505.0, 15.0, 47.0],
    );
    let mut to = Entity::new();
    to.set(b"classname", b"info_teleport_destination").unwrap();
    to.set(b"origin", b"-482 0 32").unwrap();
    map.push_entity(to);
    let explored = explored(&progs, &map, 1440, Goal::Exit);
    assert!(explored.left && explored.frame < 720, "{}", explored.frame);
}

// spec NAV-4.4: a player stands while its first move is tried, 24 frames of it in each of its own,
// and does not stand again before it arrives, as it tries each next move while it makes one
#[test]
fn a_player_thinks_ahead() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let east = room(&[([0.0, 200.0], 16.0), ([200.0, 512.0], 32.0)]);
    let (mut world, nav, moves) = played(&progs, &east);
    let mut journey = Journey::new(moves.into());
    let to = Vec3::new(400.0, 0.0, 56.0);
    let mut stood = Vec::new();
    for _ in 0..720 {
        let Step::Move(command) = journey.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            to,
        ) else {
            break;
        };
        stood.push(command == UserCmd::default());
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    let first = stood.iter().take_while(|&&stands| stands).count();
    // It is 400 to the step at 320 a second: about 90 frames.
    assert!((3..=6).contains(&first), "{first}");
    assert!(!stood[first..].contains(&true));
}

// spec NAV-3.10: a crate on the way over a floor, to a move's start or to a point, is gone round
#[test]
fn a_player_goes_round_a_crate() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
    let mut block = Entity::new();
    block.set(b"classname", b"misc_crate").unwrap();
    block.set(b"origin", b"-200 0 0").unwrap();
    map.push_entity(block);
    let bsp = compiled(&map);
    for to in [[-90.0, 0.0, 24.0], [300.0, 0.0, 40.0]].map(Vec3::from_array) {
        let (end, at) = travelled(&progs, &bsp, to, 720);
        assert_eq!(end, Some(Step::Arrived), "{to:?} {at:?}");
    }
}

// spec NAV-3.10: a player that runs after another, who walks about behind a crate, goes round it
#[test]
fn a_player_goes_round_a_crate_after_one_that_walks() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    let mut block = Entity::new();
    block.set(b"classname", b"misc_crate").unwrap();
    block.set(b"origin", b"-200 0 0").unwrap();
    map.push_entity(block);
    let bsp = compiled(&map);
    // How many units to a side the other goes at a time, and after how many frames.
    for (units, frames) in [(1.0, 1_u16), (30.0, 7), (100.0, 10), (100.0, 72)] {
        let (mut world, nav, moves) = played(&progs, &bsp);
        let id = ClientId::FIRST;
        let mut journey = Journey::new(moves.into());
        let is_past = (0..360).any(|frame| {
            let level = Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            };
            let side = if frame % (2 * frames) < frames {
                -0.5
            } else {
                0.5
            };
            let step = journey.step(level, Vec3::new(-60.0, side * units, 24.0));
            let Step::Move(command) = step else {
                return step == Step::Arrived;
            };
            world.set_command(id, command);
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
            world.player_view(id).unwrap().0.x() > -150.0
        });
        assert!(is_past, "{units} units each {frames} frames");
    }
}

// spec NAV-3.10: a player that goes round a crate, and is to go back all at once, runs straight there
#[test]
fn a_player_with_somewhere_else_to_go_leaves_off_going_round() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    let mut block = Entity::new();
    block.set(b"classname", b"misc_crate").unwrap();
    block.set(b"origin", b"-200 0 0").unwrap();
    map.push_entity(block);
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let mut journey = Journey::new(moves.into());
    let mut asides = Vec::new();
    while asides.len() < 20 && world.time() < 10.0 {
        let level = Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        };
        let aside = world.player_view(id).unwrap().0.y().abs();
        let goes_back = aside > 4.0 || !asides.is_empty();
        let to = if goes_back { -440.0 } else { -90.0 };
        if goes_back {
            asides.push(aside);
        }
        let Step::Move(command) = journey.step(level, Vec3::new(to, 0.0, 24.0)) else {
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    // Going round takes it some 90 units to the side.
    assert_eq!(asides.len(), 20);
    assert!(asides.iter().all(|&aside| aside < 20.0), "{asides:?}");
}

// spec NAV-4.6: a player on top of a crate, which is no place, steps off it and goes on its way
#[test]
fn a_player_at_no_place_steps_off_to_one() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
    let mut block = Entity::new();
    block.set(b"classname", b"misc_crate").unwrap();
    block.set(b"origin", b"-200 0 0").unwrap();
    map.push_entity(block);
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let up = QcValue::Vector([-200.0, 0.0, 90.0]);
    world
        .set_field_value(&progs, id.edict(), "origin", &up)
        .unwrap();
    let mut journey = Journey::new(moves.into());
    let to = Vec3::new(-400.0, 60.0, 24.0);
    let mut end = None;
    for _ in 0..1080 {
        let step = journey.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            to,
        );
        let Step::Move(command) = step else {
            end = Some(step);
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    assert_eq!(end, Some(Step::Arrived));
}

// spec NAV-4.6: a player at a place that no move leads from goes to the nearest other, by a move
// that it tries first
#[test]
fn a_player_at_a_place_with_no_moves_goes_to_another() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let map = room_map(&[([0.0, 512.0], 16.0)], None);
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let start = QcValue::Vector([-100.0, 0.0, 24.0]);
    world
        .set_field_value(&progs, id.edict(), "origin", &start)
        .unwrap();
    let here = nav.areas.place_at(Vec3::new(-100.0, 0.0, 24.0));
    assert!(moves.iter().any(|m| Some(m.from) == here));
    let mut journey = Journey::new(
        moves
            .iter()
            .filter(|m| Some(m.from) != here)
            .copied()
            .collect(),
    );
    let to = Vec3::new(400.0, 0.0, 40.0);
    let mut end = None;
    for _ in 0..1080 {
        let step = journey.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            to,
        );
        let Step::Move(command) = step else {
            end = Some(step);
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    assert_eq!(end, Some(Step::Arrived));
}

// spec NAV-4.6: a player at a place that no move leads from, between walls that go down after a
// minute, tries the ways to the other places again until then
#[test]
fn a_player_at_a_place_with_no_moves_tries_again() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
    for (from, to) in [(-150.0, -140.0), (-60.0, -50.0)] {
        put(
            &mut map,
            b"func_late",
            [from, -127.0, 0.0],
            [to, 127.0, 200.0],
        );
    }
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let id = ClientId::FIRST;
    let start = QcValue::Vector([-100.0, 0.0, 24.0]);
    world
        .set_field_value(&progs, id.edict(), "origin", &start)
        .unwrap();
    let here = nav.areas.place_at(Vec3::new(-100.0, 0.0, 24.0));
    let others = moves.iter().filter(|m| Some(m.from) != here).copied();
    let mut journey = Journey::new(others.collect());
    let to = Vec3::new(400.0, 0.0, 40.0);
    let mut end = Step::NoRoute;
    while end != Step::Arrived && world.time() < 90.0 {
        end = journey.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            to,
        );
        if let Step::Move(command) = end {
            world.set_command(id, command);
        }
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    assert_eq!(end, Step::Arrived);
}

// spec NAV-6.2, NAV-6.8, NAV-6.9: a player that is to go to a point behind a shut door knows no way
// there at first; it finds what opens the door, and goes to the point, by the way out but not out
#[test]
fn a_player_finds_the_way_to_a_point_it_has_not_seen() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let mut map = shut_room();
    put(
        &mut map,
        b"trigger_once",
        [-508.0, 80.0, 0.0],
        [-470.0, 124.0, 60.0],
    );
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let to = Vec3::new(300.0, 0.0, 32.0);
    let here = Vec3::new(-400.0, 0.0, 24.0);
    let mut ways = Vec::new();
    let mut end = None;
    for _ in 0..2880 {
        let step = navigator.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            Goal::Place(to),
        );
        ways.push(navigator.route_lengths(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            &[here, to],
            TravelFlags::Slime,
        ));
        let Step::Move(command) = step else {
            end = Some(step);
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    assert_eq!(end, Some(Step::Arrived));
    let me = Player::of(&world, &progs, id).unwrap();
    assert!(
        (me.position - to).with_z(0.0).length() < 24.0,
        "{:?}",
        me.position
    );
    assert_eq!(ways[1][1], None, "it has not seen what is behind the door");
    assert_eq!(ways[1][0], Some(0.0), "it is on that floor");
    let known = ways.iter().filter_map(|ways| ways[1]).collect::<Vec<_>>();
    assert!(known.iter().any(|&far| far > 100.0), "{known:?}");
}

// spec NAV-6.8: a player that is not to leave the level goes all over it, but not out by the way
// that it sees
#[test]
fn a_player_that_is_not_to_leave_stays() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [470.0, 90.0, 0.0],
        [510.0, 124.0, 100.0],
    );
    assert!(explored(&progs, &map, 1440, Goal::Exit).left);
    assert!(!explored(&progs, &map, 720, Goal::Explore).left);
    // Nor by one that lies across the only way to the other half, though it knows of that half.
    let mut map = room_map(&[([0.0, 512.0], 16.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [-40.0, -127.0, 0.0],
        [40.0, 127.0, 100.0],
    );
    assert!(explored(&progs, &map, 1440, Goal::Exit).left);
    assert!(!explored(&progs, &map, 720, Goal::Explore).left);
}

/// A room with a shelf 160 units up in its east half, which no jump reaches, and the way out on it.
fn shelf_room() -> MapFile {
    let mut map = room_map(&[([0.0, 512.0], 160.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [400.0, -120.0, 160.0],
        [510.0, 120.0, 250.0],
    );
    map
}

// spec NAV-6.10: a player that sees a teleporter finds out where it leads, and goes there by it
#[test]
fn a_player_goes_by_a_teleporter() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shelf_room();
    assert!(!explored(&progs, &map, 720, Goal::Exit).left, "no way up");
    put(
        &mut map,
        b"trigger_teleport",
        [-500.0, 108.0, 0.0],
        [0.0, 127.0, 80.0],
    );
    let mut to = Entity::new();
    to.set(b"classname", b"info_teleport_destination").unwrap();
    to.set(b"origin", b"100 0 190").unwrap();
    map.push_entity(to);
    let explored = explored(&progs, &map, 480, Goal::Exit);
    // It does not come there by chance, as it goes all over the room.
    assert!(explored.left && explored.frame < 300, "{}", explored.frame);
}

// spec NAV-6.10: a teleporter under water sends a player into the air over a shelf, where it comes
// to rest only once it has fallen, as in the tunnel of id's e4m7
#[test]
fn a_player_is_sent_out_of_water() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([340.0, 512.0], 160.0)], None);
    let pool = cuboid([0.0, -128.0, -256.0], [340.0, 128.0, -16.0], "*water1");
    map.entities[0].items.push(Item::Brush(pool));
    for (class, min, max) in [
        (
            b"trigger_teleport".as_slice(),
            [100.0, -60.0, -240.0],
            [240.0, 60.0, -200.0],
        ),
        (
            b"trigger_changelevel",
            [460.0, -120.0, 160.0],
            [510.0, 120.0, 250.0],
        ),
    ] {
        put(&mut map, class, min, max);
    }
    let mut to = Entity::new();
    to.set(b"classname", b"info_teleport_destination").unwrap();
    to.set(b"origin", b"390 0 214").unwrap();
    map.push_entity(to);
    assert!(explored(&progs, &map, 2880, Goal::Exit).left);
}

// spec NAV-6.10: a wind that hangs over the floor is jumped up into, and what it blows the player
// on to is come to by it
#[test]
fn a_player_jumps_into_a_wind_that_takes_it_up() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shelf_room();
    put(
        &mut map,
        b"trigger_push",
        [-120.0, -60.0, 76.0],
        [-40.0, 60.0, 180.0],
    );
    assert!(explored(&progs, &map, 1440, Goal::Exit).left);
}

// spec NAV-4.11, NAV-6.10: a wind that holds a player up beside a shelf leads to the shelf, as the
// player steers there from it
#[test]
fn a_player_leaves_a_wind_for_a_shelf() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = shelf_room();
    // A shaft with an opening at the floor on one side, and open to the shelf at the top of the
    // other.
    for (min, max) in [
        ([-160.0, 50.0, 0.0], [0.0, 128.0, 256.0]),
        ([-160.0, -128.0, 0.0], [0.0, -50.0, 256.0]),
        ([-160.0, -50.0, 80.0], [-140.0, 50.0, 256.0]),
        ([-40.0, -50.0, 0.0], [0.0, 50.0, 160.0]),
    ] {
        let wall = cuboid(min, max, "rock");
        map.entities[0].items.push(Item::Brush(wall));
    }
    put(
        &mut map,
        b"trigger_wind",
        [-130.0, -50.0, 0.0],
        [-50.0, 50.0, 150.0],
    );
    let explored = explored(&progs, &map, 2160, Goal::Exit);
    assert!(explored.left && explored.frame < 900, "{}", explored.frame);
}

// spec NAV-6.16: a player on its way to the exit goes in at once where a teleporter leads to a
// floor that it has only seen, and leaves what it has not pressed for later
#[test]
fn a_player_goes_in_at_once_where_a_teleporter_leads_on() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], 160.0)], None);
    put(
        &mut map,
        b"trigger_teleport",
        [-420.0, 108.0, 0.0],
        [-350.0, 127.0, 80.0],
    );
    for x in [-300.0, -240.0, -180.0, -120.0, -60.0] {
        put(
            &mut map,
            b"func_dull",
            [x, 115.0, 0.0],
            [x + 20.0, 127.0, 60.0],
        );
    }
    let mut to = Entity::new();
    to.set(b"classname", b"info_teleport_destination").unwrap();
    to.set(b"origin", b"100 0 190").unwrap();
    map.push_entity(to);
    let explored = explored(&progs, &map, 2160, Goal::Exit);
    let up = explored.path.iter().position(|at| at.z() > 160.0);
    assert!(up.is_some_and(|frame| frame < 300), "{up:?}");
}

// spec NAV-6.16: a player that runs up to a teleporter comes to rest before it finds out where that
// leads, and so goes in at once, however long the way through is and whatever is near
#[test]
fn a_player_that_runs_up_to_a_teleporter_goes_in_at_once() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut map = room_map(&[([0.0, 512.0], -240.0)], None);
    for (min, max) in [
        ([-16.0, -128.0, 0.0], [0.0, 128.0, 256.0]),
        ([-250.0, -128.0, 0.0], [-16.0, 128.0, 16.0]),
        ([-150.0, -128.0, 16.0], [-16.0, 128.0, 32.0]),
    ] {
        map.entities[0]
            .items
            .push(Item::Brush(cuboid(min, max, "rock")));
    }
    put(
        &mut map,
        b"trigger_teleport",
        [-240.0, -128.0, 84.0],
        [-190.0, 128.0, 150.0],
    );
    for x in [-120.0, -60.0] {
        put(
            &mut map,
            b"func_dull",
            [x, 115.0, 32.0],
            [x + 20.0, 127.0, 90.0],
        );
    }
    let mut to = Entity::new();
    to.set(b"classname", b"info_teleport_destination").unwrap();
    to.set(b"origin", b"100 0 200").unwrap();
    map.push_entity(to);
    let explored = explored(&progs, &map, 2160, Goal::Exit);
    let there = explored.path.iter().position(|at| at.x() > 50.0);
    assert!(there.is_some_and(|frame| frame < 200), "{there:?}");
}

// spec NAV-6.16: a player that a wind holds against a wall never comes to rest, and still finds out
// where the wind leads, so that it says in the end that it has no way out
#[test]
fn a_player_that_a_wind_holds_against_a_wall_has_no_way_out() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let mut map = room_map(&[([0.0, 512.0], 160.0)], None);
    put(
        &mut map,
        b"trigger_shove",
        [-510.0, -127.0, 0.0],
        [-300.0, 127.0, 200.0],
    );
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    for _ in 0..14_400 {
        let Step::Move(command) = navigator.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            Goal::Exit,
        ) else {
            return;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    panic!("it still waits: {:?}", navigator.known());
}

// spec NAV-6.16: a player goes into no teleporter that leads into lava
#[test]
fn a_player_goes_into_no_teleporter_that_leads_into_lava() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    for (liquid, goes_in) in [("*water1", true), ("*lava1", false)] {
        let mut map = room_map(&[([0.0, 512.0], -240.0)], None);
        let pool = cuboid([0.0, -128.0, -240.0], [512.0, 128.0, -100.0], liquid);
        map.entities[0].items.push(Item::Brush(pool));
        let wall = cuboid([-16.0, -128.0, 0.0], [0.0, 128.0, 256.0], "rock");
        map.entities[0].items.push(Item::Brush(wall));
        put(
            &mut map,
            b"trigger_teleport",
            [-420.0, 108.0, 0.0],
            [-350.0, 127.0, 80.0],
        );
        let mut to = Entity::new();
        to.set(b"classname", b"info_teleport_destination").unwrap();
        to.set(b"origin", b"200 0 -130").unwrap();
        map.push_entity(to);
        let explored = explored(&progs, &map, 2160, Goal::Exit);
        let went_in = explored.path.iter().any(|at| at.x() > 0.0);
        assert_eq!(went_in, goes_in, "{liquid}");
    }
}

// spec NAV-6.7, NAV-6.10: a player does not go again into a teleporter that leads where it did, and
// says that it has no way out once it has been everywhere and has used all again for two minutes
#[test]
fn a_player_leaves_a_teleporter_that_leads_where_it_did() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let mut map = room_map(&[([0.0, 512.0], 160.0)], None);
    put(
        &mut map,
        b"trigger_teleport",
        [-500.0, 108.0, 0.0],
        [-300.0, 127.0, 80.0],
    );
    let mut to = Entity::new();
    to.set(b"classname", b"info_teleport_destination").unwrap();
    to.set(b"origin", b"100 0 190").unwrap();
    map.push_entity(to);
    let (mut world, nav, _) = played(&progs, &compiled(&map));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let mut was_up = 0.0;
    for _ in 0..12_960 {
        let is_up = Player::of(&world, &progs, id).unwrap().position.z() > 160.0;
        if is_up {
            was_up = world.time();
        }
        let Step::Move(command) = navigator.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            Goal::Exit,
        ) else {
            // It has gone up again to be on all of the floor there, and then no more.
            assert!(
                (1.0..30.0).contains(&was_up) && world.time() > 120.0,
                "{was_up}"
            );
            return;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    panic!("it still tries: {:?}", navigator.known());
}

// spec NAV-3.8, NAV-4.4: a player in water by a wall is thrown up by the game as it stands and
// thinks, and thinks on until it knows what to do
#[test]
fn a_player_thinks_on_as_the_water_throws_it_up() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let mut map = room_map(&[([256.0, 512.0], 0.0)], None);
    let mut group = Entity::new();
    group.set(b"classname", b"func_group").unwrap();
    let pool = cuboid([0.0, -128.0, -256.0], [256.0, 128.0, -16.0], "*water1");
    group.items.push(Item::Brush(pool));
    map.push_entity(group);
    let (mut world, nav, moves) = played(&progs, &compiled(&map));
    let by_the_rim = QcValue::Vector([238.0, 0.0, -36.0]);
    world
        .set_field_value(&progs, id.edict(), "origin", &by_the_rim)
        .unwrap();
    let mut journey = Journey::new(moves.into());
    let to = Vec3::new(-300.0, 0.0, 24.0);
    let mut end = None;
    for _ in 0..720 {
        let step = journey.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            to,
        );
        let Step::Move(command) = step else {
            end = Some(step);
            break;
        };
        world.set_command(id, command);
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    let at = Player::of(&world, &progs, id).unwrap().position;
    assert_eq!(end, Some(Step::Arrived), "{at:?}");
}

// spec NAV-4.21, NAV-6.9: the way over two floors is as long as the run over both of them
#[test]
fn a_way_is_as_long_as_the_run_over_its_floors() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let id = ClientId::FIRST;
    let (mut world, nav, _) = played(&progs, &room(&[([0.0, 512.0], 16.0)]));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let to = Vec3::new(300.0, 0.0, 40.0);
    for _ in 0..8 {
        let _ = navigator.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            Goal::Place(to),
        );
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
    }
    let way = navigator.route_lengths(
        Level {
            map: &nav,
            world: &world,
            progs: &progs,
            id,
        },
        &[to],
        TravelFlags::Slime,
    )[0]
    .unwrap();
    // 700 straight on, and a little for the step.
    assert!((695.0..760.0).contains(&way), "{way}");
}

// spec NAV-6.8, NAV-6.11: a player that only looks about soon has seen a room and has no way on,
// and does not go over all of its floors; it may then go to any of the places that it has seen
#[test]
fn a_player_that_looks_about_is_done_once_it_has_seen_the_level() {
    let id = ClientId::FIRST;
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let (mut world, nav, _) = played(&progs, &room(&[([0.0, 512.0], 16.0)]));
    let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
    let is_done = (0..720).any(|_| {
        let step = navigator.step(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            Goal::Explore,
        );
        world.frame(&progs, FRAME).unwrap();
        drop(world.take_messages(id));
        step == Step::NoRoute
    });
    assert!(is_done);
    let (seen, been) = navigator.known();
    assert_eq!((seen, been), (nav.areas.floors().len(), 1));
    let place = |n| {
        navigator.place_seen(
            Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            },
            n,
        )
    };
    assert!((0..seen).all(|n| place(n).is_some()));
    assert_eq!(place(seen), None);
}

// spec NAV-2.7: a player that stands in shallow lava runs on through it as over any floor
#[test]
fn a_player_in_shallow_lava_does_not_brake() {
    let progs_bytes = progs_of(GAME);
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut took = Vec::new();
    for liquid in [None, Some("*lava1")] {
        let mut map = room_map(&[([0.0, 400.0], -16.0), ([400.0, 512.0], 0.0)], None);
        if let Some(liquid) = liquid {
            let pool = cuboid([0.0, -128.0, -16.0], [400.0, 128.0, -2.0], liquid);
            map.entities[0].items.push(Item::Brush(pool));
        }
        let (mut world, nav, _) = played(&progs, &compiled(&map));
        let id = ClientId::FIRST;
        let at = QcValue::Vector([40.0, 0.0, 8.0]);
        world
            .set_field_value(&progs, id.edict(), "origin", &at)
            .unwrap();
        let mut navigator = Navigator::new(&nav, &Player::of(&world, &progs, id).unwrap());
        let began = world.time();
        let mut end = None;
        for _ in 0..1440 {
            let level = Level {
                map: &nav,
                world: &world,
                progs: &progs,
                id,
            };
            let step = navigator.step(level, Goal::Place(Vec3::new(370.0, 0.0, 8.0)));
            let Step::Move(command) = step else {
                end = Some(step);
                break;
            };
            world.set_command(id, command);
            world.frame(&progs, FRAME).unwrap();
            drop(world.take_messages(id));
        }
        assert_eq!(end, Some(Step::Arrived), "{liquid:?}");
        took.push(world.time() - began);
    }
    assert!(took[1] < took[0] * 1.2, "{took:?}");
}
