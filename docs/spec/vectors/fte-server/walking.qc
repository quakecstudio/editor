// SPDX-License-Identifier: GPL-3.0-or-later
// Monsters that take a step, and entities put on the ground (FTEBI-22).
void(string text,...) print = #0;
string(vector) vtos = #0;
string(string s) precache_model = #0;
string(float) ftos = #0;
string(string fmt, ...) sprintf = #0;
entity() spawn = #0;
void(entity) remove = #0;
void(entity ent, vector neworg) setorigin = #0;
void(entity e, vector min, vector max) setsize = #0;
entity(entity start, .string field, string match) find = #0;
void(string cvarname, string valuetoset) cvar_set = #0;
float() droptofloor = #0;
float(entity ent) checkbottom = #0;
float(float yaw, float dist, optional float settraceglobals) walkmove = #0;
float(float yaw, float dist, optional float settraceglobals) walkmovedist = #0;
int(float x, float y, float z, float settrace) call_movestep = #0:movestep;
void(float step) movetogoal = #0;

const float SOLID_NOT = 0, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3;
const float MOVETYPE_STEP = 4;
const float FL_FLY = 1, FL_SWIM = 2, FL_MONSTER = 32, FL_ONGROUND = 512, FL_PARTIALGROUND = 1024;

.vector gravitydir;
.float hull;
entity monster, enemy_of_it, wall;
float waits;

// A level that goes on after it has settled needs the player's model.
void() worldspawn = { precache_model("progs/player.mdl"); };

string(entity e) who =
{
	if (e == world) return "world";
	if (e == wall) return "wall";
	if (e == monster) return "monster";
	if (e == enemy_of_it) return "enemy";
	return "another";
};

void(string s, float done) told =
{
	print(s, " ", ftos(done), sprintf(" %.4v ", monster.origin), sprintf("%.4v ", monster.angles));
	print(ftos(monster.flags), " ", who(monster.groundentity), " ", ftos(monster.ideal_yaw), "\n");
};

void(vector at, float given) stands =
{
	monster.flags = given;
	monster.groundentity = world;
	setorigin(monster, at);
};

void(vector at, float given, float yaw, float dist) walks =
{
	stands(at, given);
	told("walk", walkmove(yaw, dist));
};

void() drops =
{
	print("== droptofloor\n");
	// spec FTEBI-22.4
	stands('100 100 200', 0); told("drop", droptofloor());
	stands('440 440 200', 0); told("on the step", droptofloor());
	cvar_set("pr_droptofloorunits", "40");
	stands('100 100 200', 0); told("too far", droptofloor());
	stands('100 100 50', 0); told("near", droptofloor());
	cvar_set("pr_droptofloorunits", "0");
	// stuck in the floor, and as a point at its feet
	stands('370 440 40', 0); told("stuck", droptofloor());
	stands('400 440 40', 0); told("its feet too", droptofloor());
	cvar_set("sv_gameplayfix_droptofloorstartsolid", "0");
	stands('370 440 40', 0); told("no second try", droptofloor());
	cvar_set("sv_gameplayfix_droptofloorstartsolid", "1");
	// with the setting, and not when it falls another way
	cvar_set("sv_gameplayfix_droptofloorstartsolid", "1");
	stands('370 440 40', 0); told("second try", droptofloor());
	stands('100 100 200', 0); told("first try", droptofloor());
	setsize(monster, '-16 -40 -24', '24 16 30');
	stands('370 440 40', 0); told("lopsided", droptofloor());
	stands('382 440 40', 0); told("its foot too", droptofloor());
	setorigin(wall, '96 120 -86');
	stands('370 440 40', 0); told("something lower", droptofloor());
	setorigin(wall, '0 0 0');
	setsize(monster, '-16 -16 -24', '16 16 32');
	monster.gravitydir = '1 0 0';
	stands('400 100 100', 0); told("sideways", droptofloor());
	stands('505 440 90', 0); told("sideways stuck", droptofloor());
	monster.gravitydir = '0 0 0';
	cvar_set("sv_gameplayfix_droptofloorstartsolid", "0");
};

void(string s, vector at) bottom =
{
	stands(at, 0);
	print(s, " ", ftos(checkbottom(monster)), "\n");
};

void() bottoms =
{
	print("== checkbottom\n");
	// spec FTEBI-22.5
	bottom("floor", '100 100 24'); bottom("air", '100 100 30'); bottom("high", '100 100 70');
	bottom("edge", '376 440 88'); bottom("step", '440 440 88'); bottom("past", '360 440 88');
	bottom("low", '100 100 41'); bottom("in water", '64 450 24');
	monster.hull = 1; bottom("point", '376 440 88'); monster.hull = 0;
	monster.gravitydir = '1 0 0';
	bottom("on a wall", '488 100 100'); bottom("off it", '440 100 100');
	monster.gravitydir = '-1 0 0';
	bottom("the other", '16 100 100'); bottom("off that", '60 100 100');
	monster.gravitydir = '0 0 0';
};

// A foot over a ledge, which is the top of the wall, `height` over the floor.
void(float height, float over) ledge =
{
	setorigin(wall, [0, 0, height - 96]);
	setsize(monster, '-24 -24 -24', '24 24 32');
	bottom(sprintf("ledge %g %g", height, over), [272, 288, height + 24 + over]);
	setsize(monster, '-16 -16 -24', '16 16 32');
	setorigin(wall, '0 0 0');
};

void() feet =
{
	print("== feet\n");
	// spec FTEBI-22.5: how far each corner is below the middle
	bottom("over the step", '440 440 93'); bottom("half off", '390 440 93');
	ledge(10, 5); ledge(17, 2); ledge(19, 2); ledge(17, 12); ledge(19, 12); ledge(25, 5);
	setsize(monster, '-40 -16 -24', '8 16 32');
	bottom("two steps up", '100 100 60.5');
	bottom("its middle is off", '395 440 90'); bottom("its middle is on", '430 440 90');
	setsize(monster, '-16 -16 -24', '16 16 32');
	// spec FTEBI-22.5: each way that it can stand
	monster.gravitydir = '0 1 0';
	bottom("along y", '200 496 100'); bottom("off y", '200 440 100'); bottom("near y", '200 475 100');
	monster.gravitydir = '0 -1 0';
	bottom("back along y", '200 16 100'); bottom("off back", '200 70 100'); bottom("near back", '200 38 100');
	monster.gravitydir = '1 0 0';
	bottom("along x", '496 100 100'); bottom("near x", '485 100 100');
	setorigin(wall, '-156 -188 30'); setsize(monster, '-16 -16 -16', '16 16 16');
	bottom("near something low", '78 100 94'); bottom("nearer", '83 100 94');
	bottom("lower", '78 100 80');
	setorigin(wall, '0 0 0'); setsize(monster, '-16 -16 -24', '16 16 32');
	monster.gravitydir = '-1 0 0';
	bottom("near back x", '20 100 100');
	monster.gravitydir = '0 0.70710678 -0.70710678';
	bottom("between y and z", '200 200 24'); bottom("and at the wall", '200 496 100');
	monster.gravitydir = '0.70710678 0 -0.70710678';
	bottom("between x and z", '200 200 24'); bottom("and at its wall", '496 200 100');
	monster.gravitydir = '0.70710678 0.70710678 0';
	bottom("between x and y", '200 496 100'); bottom("and at the other", '496 200 100');
	monster.gravitydir = '0 0 0';
};

void() low_roofs =
{
	print("== low roofs\n");
	// spec FTEBI-22.6: it goes under what it would meet if it were a step higher
	setorigin(wall, '0 0 30'); walks('240 288 24', FL_ONGROUND, 0, 10);
	setorigin(wall, '0 0 20'); walks('240 288 24', FL_ONGROUND, 0, 10);
	setorigin(wall, '0 0 30'); walks('240 288 40', FL_ONGROUND, 0, 10);
	setorigin(wall, '0 0 24'); walks('250 288 40', FL_ONGROUND, 0, 10);
	// up a stair that is no higher than a step, and onto what it stands on then
	setorigin(wall, '0 0 -80'); walks('236 288 24', FL_ONGROUND, 0, 10);
	walks('262 288 40', FL_ONGROUND, 0, 10);
	walks('262 288 40', FL_ONGROUND | FL_PARTIALGROUND, 0, 10);
	setorigin(wall, '0 0 -76'); walks('236 288 24', FL_ONGROUND, 0, 10);
	setorigin(wall, '0 0 0');
};

void() steps =
{
	print("== walkmove\n");
	// spec FTEBI-22.7
	walks('100 100 24', FL_ONGROUND, 0, 10); walks('100 100 24', FL_ONGROUND, 30, 10);
	walks('100 100 24', 0, 0, 10); walks('490 100 24', FL_ONGROUND, 0, 10);
	// spec FTEBI-22.6: a step too high, one down, and off an edge
	walks('366 440 24', FL_ONGROUND, 0, 10); walks('376 440 88', FL_ONGROUND, 180, 20);
	walks('376 440 88', FL_ONGROUND | FL_PARTIALGROUND, 180, 20);
	walks('366 440 88', FL_ONGROUND | FL_PARTIALGROUND, 180, 20);
	walks('100 100 24', FL_ONGROUND | FL_PARTIALGROUND, 0, 10);
	walks('100 100 30', FL_ONGROUND, 0, 10); walks('100 100 50', FL_ONGROUND, 0, 10);
	// spec FTEBI-22.6: what flies goes to its enemy's height
	enemy_of_it = spawn();
	setorigin(enemy_of_it, '300 300 200');
	monster.enemy = enemy_of_it;
	walks('100 100 100', FL_FLY, 0, 10);
	setorigin(enemy_of_it, '300 300 50');
	walks('100 100 100', FL_FLY, 0, 10); walks('100 100 85', FL_FLY, 0, 10);
	walks('100 100 24', FL_FLY, 0, 10); walks('490 100 100', FL_FLY, 0, 10);
	walks('100 100 90', FL_FLY, 0, 10); walks('100 100 80', FL_FLY, 0, 10);
	setorigin(enemy_of_it, '300 300 250');
	walks('100 100 222', FL_FLY, 0, 10);
	// one that swims stays in
	setsize(monster, '-4 -4 -4', '4 4 4');
	walks('64 450 46', FL_SWIM, 0, 10); walks('100 450 20', FL_SWIM, 0, 50);
	setorigin(enemy_of_it, '300 300 200');
	walks('64 450 43', FL_SWIM, 0, 10);
	monster.enemy = world;
	walks('64 450 30', FL_SWIM, 0, 10);
	setsize(monster, '-16 -16 -24', '16 16 32');
	// spec FTEBI-22.7: with what it met
	stands('490 100 24', FL_ONGROUND);
	trace_fraction = 7;
	told("quiet", walkmove(0, 10));
	print(ftos(trace_fraction), "\n");
	told("loud", walkmove(0, 10, 1));
	print(ftos(trace_fraction), " ", vtos(trace_endpos), " ", who(trace_ent), "\n");
	stands('100 100 24', FL_ONGROUND);
	print(sprintf("%.4f", walkmovedist(30, 10)), " ", sprintf("%.4f", walkmovedist(90, 7, 1)), "\n");
	stands('490 100 24', FL_ONGROUND);
	print(sprintf("%.4f", walkmovedist(0, 10)), "\n");
	stands('100 100 24', 0);
	told("movestep", (float)call_movestep(10, 5, 0, 0));
	told("movestep", (float)call_movestep(0, 0, 40, 1));
	// along a wall
	monster.gravitydir = '1 0 0';
	walks('488 100 100', FL_ONGROUND, 0, 10); walks('488 100 100', FL_ONGROUND, 90, 10);
	walks('488 100 100', FL_FLY, 45, 10);
	monster.gravitydir = '0 0 0';
};

void(vector at, float yaw) goes =
{
	stands(at, FL_ONGROUND);
	monster.ideal_yaw = yaw;
	movetogoal(10);
	told("goal", 0);
};

// The same for a monster that turns in one step, towards a goal at `goal`.
void(string s, vector at, float yaw, vector goal) chases =
{
	setorigin(enemy_of_it, goal);
	stands(at, FL_ONGROUND);
	monster.ideal_yaw = yaw;
	movetogoal(10);
	told(s, 0);
};

// And for one that flies along a wall. How often it turns is drawn, which changes how its angles
// round, so they are not told.
void(string s, vector at, float yaw, vector goal) flies_along =
{
	setorigin(enemy_of_it, goal);
	stands(at, FL_FLY);
	monster.ideal_yaw = yaw;
	movetogoal(10);
	print(s, sprintf(" %.4v %g", monster.origin, monster.ideal_yaw), "\n");
};

void() ways =
{
	local entity post = spawn();
	print("== ways\n");
	// spec FTEBI-22.9: where it cannot go on, it goes straight to its goal
	setsize(enemy_of_it, '0 0 0', '0 0 0');
	monster.goalentity = enemy_of_it; monster.enemy = world;
	monster.yaw_speed = 360; monster.angles = '0 0 0';
	chases("north west", '490 200 24', 0, '200 350 24');
	chases("south west", '490 200 24', 0, '200 50 24');
	chases("north east", '22 200 24', 180, '400 350 24');
	chases("south east", '22 200 24', 180, '400 50 24');
	chases("west", '200 490 24', 90, '50 490 24');
	chases("east", '200 490 24', 90, '350 495 24');
	chases("south", '490 200 24', 0, '490 50 24');
	chases("north", '490 200 24', 0, '485 350 24');
	// spec FTEBI-22.9: along the axis that it is further off on, when something is in the way
	post.solid = SOLID_BBOX;
	setsize(post, '0 0 0', '16 16 60');
	setorigin(post, '118.5 118.5 0');
	chases("north first", '100 100 24', 45, '200 350 24');
	setorigin(post, '118.5 65.5 0');
	chases("south first", '100 100 24', 315, '140 10 24');
	remove(post);
	// spec FTEBI-22.8: it turns towards it by its speed, and steps once it faces it within 45 degrees
	monster.yaw_speed = 100;
	monster.angles = '0 0 0';
	chases("turned enough", '490 200 24', 0, '200 350 24');
	monster.yaw_speed = 89;
	monster.angles = '0 0 0';
	chases("not turned enough", '490 200 24', 0, '200 350 24');
	monster.yaw_speed = 90;
	monster.angles = '0 0 0';
	chases("just", '490 200 24', 0, '200 350 24');
	monster.yaw_speed = 45;
	monster.angles = '0 0 0';
	chases("just the other way", '490 200 24', 0, '490 50 24');
	// spec FTEBI-22.9: along a wall that it stands on
	monster.yaw_speed = 360;
	monster.angles = '0 0 0';
	monster.gravitydir = '1 0 0';
	setsize(monster, '-16 -16 -16', '16 16 16');
	flies_along("on a wall", '490 495 17', 45, '490 200 200');
	flies_along("up it", '490 495 17', 45, '490 495 200');
	flies_along("along it", '490 495 17', 45, '490 200 17');
	monster.yaw_speed = 10;
	monster.angles = '0 0 0';
	flies_along("turns slowly", '490 495 17', 45, '490 495 200');
	monster.angles = '0 90 0';
	flies_along("from y", '490 495 17', 45, '490 495 200');
	monster.angles = '90 0 0';
	flies_along("from below", '490 495 17', 45, '490 495 200');
	monster.angles = '270 0 0';
	flies_along("from above", '490 495 17', 45, '490 495 200');
	setsize(monster, '-16 -16 -24', '16 16 32');
	monster.gravitydir = '0 0 0';
	monster.angles = '0 0 0';
};

void() goals =
{
	print("== movetogoal\n");
	// spec FTEBI-22.9: not without the ground, nor when it is there
	setorigin(enemy_of_it, '120 100 24'); setsize(enemy_of_it, '-16 -16 -24', '16 16 32');
	monster.goalentity = monster.enemy = enemy_of_it;
	monster.yaw_speed = 20;
	monster.angles = '0 0 0';
	goes('100 100 24', 90);
	stands('100 100 24', 0); movetogoal(10); told("in the air", 0);
	// spec FTEBI-22.8: it only turns when it does not face that way. Which way it takes is drawn, but
	// every one fails in a place as narrow as it is.
	setorigin(enemy_of_it, '400 100 24');
	setsize(monster, '-16 -16 -24', '16 16 32');
	stands('100 100 -8', FL_ONGROUND);
	monster.ideal_yaw = 90; monster.angles = '0 0 0'; monster.yaw_speed = 0;
	movetogoal(10);
	told("stuck", 0);
};

void() goes_on =
{
	waits = waits - 1;
	if (waits)
		return;
	self = monster = spawn();
	monster.solid = SOLID_SLIDEBOX;
	monster.movetype = MOVETYPE_STEP;
	setsize(monster, '-16 -16 -24', '16 16 32');
	drops(); bottoms(); feet(); steps(); low_roofs(); goals(); ways();
	remove(monster); remove(enemy_of_it);
	self = world;
	test_frames = 0;
};

void() test =
{
	wall = find(world, targetname, "wall");
	// FTE reads the height of a step after the level's first frames.
	waits = 4;
	test_frame = goes_on;
	test_frames = 1;
};
