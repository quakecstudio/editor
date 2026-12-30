// SPDX-License-Identifier: GPL-3.0-or-later
// What the server does with entities in each frame: they think, fall, bounce, follow, push and go through portals.

const float SOLID_NOT = 0, SOLID_TRIGGER = 1, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3, SOLID_BSP = 4, SOLID_PORTAL = 21;
const float MOVETYPE_NONE = 0, MOVETYPE_ANGLENOCLIP = 1, MOVETYPE_WALK = 3, MOVETYPE_STEP = 4, MOVETYPE_FLY = 5;
const float MOVETYPE_TOSS = 6, MOVETYPE_PUSH = 7, MOVETYPE_NOCLIP = 8, MOVETYPE_FLYMISSILE = 9, MOVETYPE_BOUNCE = 10;
const float MOVETYPE_BOUNCEMISSILE = 11, MOVETYPE_FOLLOW = 12, MOVETYPE_PUSHPULL = 13, MOVETYPE_SWIM = 14;
const float MOVETYPE_FLY_WORLDONLY = 33;
const float FL_FLY = 1, FL_SWIM = 2, FL_ONGROUND = 512;

.float gravity, bouncefactor, bouncestop, friction, movechainflag;
.vector gravitydir, punchangle;
.entity movechain;
.void() customphysics, chainmoved;
.vector(vector o, vector a) camera_transform;
float physics_mode = 2;

entity wall;

void(string s) title = { print("== ", s, "\n"); };

void(entity e) told =
{
	print(e.classname, " ", vtos(e.origin), " ", vtos(e.velocity), " ");
	print(vtos(e.angles), " ", ftos(e.flags), " ", e.groundentity ? e.groundentity.classname : "none", "\n");
};

void() touched = { print(self.classname, " touches ", other.classname, "\n"); };

entity(string name, float kind, float solidity, vector at) made =
{
	local entity e = spawn();
	e.classname = name; e.movetype = kind; e.solid = solidity; e.touch = touched;
	setsize(e, '-8 -8 -8', '8 8 8');
	setorigin(e, at);
	return e;
};

// Runs `frames` frames and tells where `e` is after each.
void(entity e, float frames) watch =
{
	for (; frames > 0; frames--) { sleep(0); told(e); }
};

void() falls =
{
	local entity e;
	title("toss");
	// spec FTEBI-21.17, FTEBI-21.23, FTEBI-21.26
	e = made("tossed", MOVETYPE_TOSS, SOLID_BBOX, '100 100 100'); e.velocity = '50 20 100'; e.avelocity = '0 90 0';
	watch(e, 9); remove(e);
	title("bounce");
	e = made("bounced", MOVETYPE_BOUNCE, SOLID_BBOX, '100 100 60'); e.velocity = '80 0 -100';
	watch(e, 12); remove(e);
	e = made("rubber", MOVETYPE_BOUNCE, SOLID_BBOX, '100 100 40'); e.velocity = '80 0 -100';
	e.bouncefactor = 0.9; e.bouncestop = 0.2;
	watch(e, 6); remove(e);
	title("bouncemissile");
	e = made("ball", MOVETYPE_BOUNCEMISSILE, SOLID_BBOX, '30 100 60'); e.velocity = '-300 0 0';
	watch(e, 4); remove(e);
	title("fly");
	e = made("missile", MOVETYPE_FLYMISSILE, SOLID_BBOX, '470 100 60'); e.velocity = '300 0 0';
	watch(e, 3); remove(e);
	e = made("flier", MOVETYPE_FLY, SOLID_BBOX, '470 100 60'); e.velocity = '300 0 10';
	watch(e, 3); remove(e);
	e = made("swimmer", MOVETYPE_SWIM, SOLID_BBOX, '470 100 60'); e.velocity = '300 0 10';
	watch(e, 3); remove(e);
	title("fly worldonly");
	e = made("ghost", MOVETYPE_FLY_WORLDONLY, SOLID_BBOX, '236 288 64'); e.velocity = '300 0 0';
	watch(e, 3); remove(e);
	title("noclip");
	e = made("passes", MOVETYPE_NOCLIP, SOLID_NOT, '470 100 60'); e.velocity = '300 0 0'; e.avelocity = '10 20 30';
	watch(e, 2);
	e.movetype = MOVETYPE_ANGLENOCLIP; watch(e, 1); remove(e);
	title("gravity");
	// spec FTEBI-21.15: the program's own field, when it has one
	e = made("light", MOVETYPE_TOSS, SOLID_BBOX, '100 100 100'); e.gravity = 0.25; watch(e, 3); remove(e);
	e = made("sideways", MOVETYPE_TOSS, SOLID_BBOX, '60 100 100'); e.gravitydir = '-1 0 0'; watch(e, 5); remove(e);
	title("water");
	// spec FTEBI-21.25
	e = made("dropped", MOVETYPE_TOSS, SOLID_BBOX, '64 450 80'); e.velocity = '0 0 -100';
	for (float i = 0; i < 4; i++)
	{
		sleep(0); told(e); print(ftos(e.watertype), " ", ftos(e.waterlevel), "\n");
	}
	remove(e);
	title("speed");
	// spec FTEBI-21.19
	e = made("fast", MOVETYPE_NOCLIP, SOLID_NOT, '100 100 100'); e.velocity = '20000 -30000 5'; watch(e, 1); remove(e);
};

void() steps =
{
	local entity e;
	title("step");
	// spec FTEBI-21.22, FTEBI-21.27
	e = made("stands", MOVETYPE_STEP, SOLID_SLIDEBOX, '100 100 60'); watch(e, 5);
	e.velocity = '100 0 200'; e.flags = e.flags - (e.flags & FL_ONGROUND); watch(e, 7); remove(e);
	e = made("slides", MOVETYPE_STEP, SOLID_SLIDEBOX, '460 100 60'); e.velocity = '400 100 50'; watch(e, 5); remove(e);
	e = made("hovers", MOVETYPE_STEP, SOLID_SLIDEBOX, '100 100 60'); e.flags = FL_FLY; e.velocity = '100 0 0';
	watch(e, 3); remove(e);
	title("walk");
	// spec FTEBI-21.36, FTEBI-21.37
	e = made("walks", MOVETYPE_WALK, SOLID_SLIDEBOX, '340 450 40'); e.velocity = '200 0 0'; watch(e, 6); remove(e);
	e = made("runs", MOVETYPE_WALK, SOLID_SLIDEBOX, '460 100 9'); e.velocity = '300 200 0'; watch(e, 4); remove(e);
};

float rounds;
void() thinks =
{
	rounds++;
	if (rounds < 6) self.nextthink = self.nextthink + 0.03;
	print("think ", ftos(rounds), "\n");
};
void() removes = { print("removes\n"); remove(self); };

void() thoughts =
{
	local entity e;
	title("think");
	// spec FTEBI-21.20: more than one in a frame
	e = made("thinker", MOVETYPE_NONE, SOLID_NOT, '100 100 100'); e.think = thinks; e.nextthink = time + 0.05;
	sleep(0); print("frame\n"); sleep(0); print("frame\n"); sleep(0); print("frame\n");
	cvar_set("sv_gameplayfix_multiplethinks", "0");
	rounds = 0; e.nextthink = time + 0.05;
	sleep(0); print("frame\n"); sleep(0); print("frame\n"); sleep(0); print("frame\n");
	cvar_set("sv_gameplayfix_multiplethinks", "1");
	e.nextthink = 0; sleep(0);
	e.movetype = MOVETYPE_TOSS; e.think = removes; e.nextthink = time + 0.05; sleep(0); print("gone\n");
};

void() custom = { print("custom ", self.classname, "\n"); };
void() chained = { print("chained ", self.classname, "\n"); };

void() chains =
{
	local entity e, f, g;
	title("follow");
	// spec FTEBI-21.24
	e = made("leader", MOVETYPE_NOCLIP, SOLID_NOT, '100 100 100'); e.velocity = '100 0 0'; e.avelocity = '0 100 0';
	f = made("follower", MOVETYPE_FOLLOW, SOLID_NOT, '120 100 100'); f.aiment = e; f.view_ofs = '20 0 0';
	watch(f, 3); remove(f);
	title("chain");
	// spec FTEBI-21.28
	f = made("first", MOVETYPE_NONE, SOLID_BBOX, '200 200 100'); g = made("second", MOVETYPE_NONE, SOLID_BBOX, '300 200 100');
	e.movechain = f; f.movechain = g; g.flags = 32768; f.chainmoved = chained;
	watch(f, 2); told(g); e.movechain = world;
	remove(e); remove(f); remove(g);
	title("custom");
	// spec FTEBI-21.18
	e = made("own", MOVETYPE_TOSS, SOLID_BBOX, '100 100 100'); e.customphysics = custom; watch(e, 2);
	title("mode");
	// spec FTEBI-21.17: the server does not read `physics_mode`
	e.customphysics = __NULL__; e.think = thinks; rounds = 5; e.nextthink = time + 0.05;
	physics_mode = 1; watch(e, 2); physics_mode = 0; e.nextthink = time + 0.05; watch(e, 2); physics_mode = 2; watch(e, 1);
	remove(e);
	title("retouch");
	e = made("trigger", MOVETYPE_NONE, SOLID_TRIGGER, '100 100 50');
	f = made("inside", MOVETYPE_NONE, SOLID_BBOX, '100 100 50');
	force_retouch = 2; watch(f, 3); remove(e); remove(f);
};

void() blocks = { print(self.classname, " blocked by ", other.classname, "\n"); };
void() arrives = { print(self.classname, " arrives\n"); self.velocity = '0 0 0'; self.avelocity = '0 0 0'; };

void(string why, vector speed, vector turn, float lasts) moves =
{
	print(why, "\n");
	wall.velocity = speed; wall.avelocity = turn; wall.think = arrives; wall.nextthink = wall.ltime + lasts;
};

void() pushes =
{
	local entity e, f;
	title("push");
	// spec FTEBI-21.30, FTEBI-21.31
	wall = find(world, targetname, "wall"); wall.blocked = blocks; wall.touch = touched;
	moves("alone", '20 0 0', '0 0 0', 0.25); watch(wall, 4);
	e = made("rider", MOVETYPE_STEP, SOLID_SLIDEBOX, '275 288 104.5'); watch(e, 3);
	moves("lifts", '0 0 20', '0 0 0', 0.35);
	for (float i = 0; i < 5; i++) { sleep(0); told(wall); told(e); }
	moves("carries", '-20 0 0', '0 0 0', 0.25);
	for (float i = 0; i < 4; i++) { sleep(0); told(wall); told(e); }
	title("turn");
	// spec FTEBI-21.32
	setorigin(wall, '0 0 0'); wall.angles = '0 0 0'; setorigin(e, '275 288 104.5'); e.velocity = '0 0 0';
	watch(e, 3);
	moves("turns", '0 0 0', '0 10 0', 0.35);
	for (float i = 0; i < 5; i++) { sleep(0); told(wall); told(e); }
	wall.angles = '0 0 0'; setorigin(wall, '0 0 0'); remove(e);
	title("crush");
	// spec FTEBI-21.33
	e = made("squeezed", MOVETYPE_STEP, SOLID_SLIDEBOX, '272 288 23'); watch(e, 1);
	moves("down", '0 0 -60', '0 0 0', 0.35);
	for (float i = 0; i < 5; i++) { sleep(0); told(wall); told(e); }
	setorigin(wall, '0 0 0'); wall.velocity = '0 0 0'; remove(e);
	f = made("corpse", MOVETYPE_STEP, SOLID_NOT, '272 288 23'); f.mins = f.maxs = '0 0 0';
	e = made("item", MOVETYPE_TOSS, SOLID_TRIGGER, '272 288 23'); watch(e, 2);
	moves("down", '0 0 -100', '0 0 0', 0.35); sleep(0); sleep(0); sleep(0); sleep(0); sleep(0);
	told(wall); told(e); told(f); print(vtos(e.mins), " ", vtos(e.maxs), "\n");
	remove(e); remove(f);
	setorigin(wall, '0 0 0'); wall.velocity = '0 0 0';
};

void(string name, vector step, vector turn, entity e) by_hand =
{
	print(name, " ", ftos(pushmove(wall, step, turn)), "\n");
	told(wall); told(e);
};

void() pushed_by_hand =
{
	local entity e;
	title("by hand");
	// spec FTEBI-21.64: a program pushes, and is told whether it could
	e = made("rider", MOVETYPE_STEP, SOLID_SLIDEBOX, '275 288 104.5'); watch(e, 3);
	by_hand("up", '0 0 8', '0 0 0', e);
	by_hand("aside", '-3 5 0', '0 0 0', e);
	by_hand("turn", '0 0 0', '0 5 0', e);
	by_hand("back", '3 -5 -8', '0 -5 0', e);
	by_hand("none", '0 0 0', '0 0 0', e);
	remove(e);
	setorigin(wall, '0 0 0'); wall.angles = '0 0 0';
	e = made("squeezed", MOVETYPE_STEP, SOLID_SLIDEBOX, '272 288 23'); watch(e, 1);
	by_hand("down", '0 0 -60', '0 0 0', e);
	remove(e);
	setorigin(wall, '0 0 0'); wall.angles = '0 0 0';
};

void() tosses =
{
	local entity e;
	title("tracetoss");
	// spec FTEBI-21.29, FTEBI-22.1
	e = made("thrown", MOVETYPE_TOSS, SOLID_BBOX, '100 100 100'); e.velocity = '200 100 100';
	tracetoss(e, world);
	print(vtos(trace_endpos), " ", vtos(trace_plane_normal), " ", trace_ent.classname, "\n");
	told(e);
	e.gravity = 0.5; tracetoss(e, world); print(vtos(trace_endpos), "\n");
	remove(e);
};

vector(vector o, vector a) through =
{
	v_forward = [v_forward_y, -v_forward_x, v_forward_z];
	v_right = [v_right_y, -v_right_x, v_right_z];
	v_up = [v_up_y, -v_up_x, v_up_z];
	return [400 + (o_y - self.origin_y), 200 - (o_x - self.origin_x), o_z];
};

void() portals =
{
	local entity e, p;
	title("portal");
	// spec FTEBI-21.12, FTEBI-21.21
	p = spawn(); p.classname = "portal"; p.solid = SOLID_PORTAL; p.impulse = 64; p.camera_transform = through;
	setsize(p, '-1 -32 -32', '1 32 32'); setorigin(p, '1 200 60'); p.angles = '0 0 0';
	traceline('100 200 60', '-10 200 60', 0, world);
	print(vtos(trace_endpos), " ", ftos(trace_fraction), " ", trace_ent.classname, "\n");
	traceline('100 260 60', '-10 260 60', 0, world);
	print(vtos(trace_endpos), " ", ftos(trace_fraction), " ", trace_ent.classname, "\n");
	e = made("traveller", MOVETYPE_FLY, SOLID_BBOX, '40 205 60'); e.velocity = '-300 0 0';
	watch(e, 5); remove(e); remove(p);
};

void() test =
{
	// FTE reads the settings of a move after the level's first two frames.
	sleep(0.4);
	// So that every frame is as long, however fast the computer is.
	cvar_set("sv_mintic", "0.1"); cvar_set("sv_maxtic", "0.1");
	sleep(0.2);
	falls(); steps(); thoughts(); chains(); pushes(); pushed_by_hand(); tosses(); portals();
};
