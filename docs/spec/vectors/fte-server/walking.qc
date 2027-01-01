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
	monster.gravitydir = '1 0 0';
	stands('400 100 100', 0); told("sideways", droptofloor());
	monster.gravitydir = '0 0 0';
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
	drops(); bottoms(); steps(); goals();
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
