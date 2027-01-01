// SPDX-License-Identifier: GPL-3.0-or-later
// Points and boxes moved through the room and past its entities, and what is at a point (FTEBI-21,
// FTEBI-22).
// Each builtin is found by its name (FTEBI-1.4).
void(string text,...) print = #0;
string(float) ftos = #0;
string(vector) vtos = #0;
entity() spawn = #0;
void(entity) remove = #0;
void(entity ent, vector neworg) setorigin = #0;
void(entity e, string m) setmodel = #0;
void(entity e, vector min, vector max) setsize = #0;
entity(entity start, .string field, string match) find = #0;
string(string fmt, ...) sprintf = #0;
float(vector pos) pointcontents = #0;
__uint(vector pos, optional float worldonly) pointcontentsmask = #0;
void(vector v1, vector v2, float flags, entity ent) traceline = #0;
void(vector start, vector mins, vector maxs, vector end, float nomonsters, entity ent) tracebox = #0;
void(vector start, vector end, vector mins, vector maxs, float nomonsters, entity ent) tracearea = #0;
// `traceline` by its number, with other counts of parameters.
void(vector from, vector to, float kind) own_line = #16;
void(vector from, vector to, float kind, entity ignored, vector low, vector high) box_line = #16;
void(optional entity ent, optional vector neworigin) touchtriggers = #0;

const float SOLID_NOT = 0, SOLID_TRIGGER = 1, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3, SOLID_CORPSE = 5;
const float SOLID_LADDER = 20, SOLID_PORTAL = 21, SOLID_BSPTRIGGER = 22;
const float FL_MONSTER = 32, FL_FINDABLE_NONSOLID = 16384;
const float CONTENT_WATER = -3;

float trace_endcontentsf;
float trace_endcontentsi;
float trace_surfaceflagsf;
float trace_dphitcontents;
string trace_surfacename;
.float dimension_solid, dimension_hit, skin, geomtype;
.int hitcontentsmaski;
.float dphitcontentsmask;

entity wall, box, other_box;

void(string s) title = { print("== ", s, "\n"); };

string(entity e) who =
{
	if (e == world) return "world";
	if (e == wall) return "wall";
	if (e == box) return "box";
	if (e == other_box) return "other box";
	return "another";
};

void() told =
{
	print(sprintf("%.5f", trace_fraction), " ", vtos(trace_endpos), " ", vtos(trace_plane_normal), " ");
	print(sprintf("%.3f", trace_plane_dist), " ", who(trace_ent));
	print(trace_allsolid ? " all solid" : "", trace_startsolid ? " starts solid" : "");
	print(trace_inopen ? " open" : "", trace_inwater ? " water" : "", " ", ftos(trace_endcontentsf));
	print(" ", ftos(trace_dphitcontents), trace_surfacename ? " named" : "", "\n");
};

void(vector from, vector to, float kind, entity ignored) line =
{
	traceline(from, to, kind, ignored);
	told();
};

void(vector from, vector low, vector high, vector to, float kind, entity ignored) thick =
{
	tracebox(from, low, high, to, kind, ignored);
	told();
};

entity(vector at, float solidity) boxed =
{
	local entity e = spawn();
	e.solid = solidity;
	setsize(e, '-16 -16 -24', '16 16 32');
	setorigin(e, at);
	return e;
};

void() the_map =
{
	title("map");
	// spec FTEBI-21.2, FTEBI-22.1, FTEBI-22.2: a line meets the map
	line('64 64 100', '64 64 -100', 0, world); line('64 64 100', '600 64 100', 0, world);
	line('64 64 100', '200 200 200', 0, world); line('64 64 100', '64 64 400', 0, world);
	line('400 64 20', '400 500 20', 0, world); line('64 64 100', '64 64 100', 0, world);
	// spec FTEBI-21.3: through water, out of it, and from inside the solid
	line('64 450 100', '64 450 10', 0, world); line('64 450 10', '64 450 100', 0, world);
	line('64 450 10', '64 450 -100', 0, world); line('64 64 -8', '64 64 100', 0, world);
	line('64 64 -8', '64 200 -8', 0, world); line('450 450 32', '450 200 32', 0, world);
	// spec FTEBI-21.9: a box takes the hull of its size
	thick('64 64 100', '-16 -16 -24', '16 16 32', '64 64 -100', 0, world);
	thick('64 64 100', '-16 -16 -24', '16 16 32', '600 64 100', 0, world);
	thick('64 64 100', '-32 -32 -24', '32 32 64', '64 64 -100', 0, world);
	thick('64 64 100', '-32 -32 -24', '32 32 64', '600 64 100', 0, world);
	thick('64 64 100', '-8 -8 -8', '8 8 8', '64 64 -100', 0, world);
	thick('64 64 100', '0 0 0', '8 8 8', '64 64 -100', 0, world);
	thick('300 450 40', '-16 -16 -24', '16 16 32', '500 450 40', 0, world);
	thick('300 450 90', '-16 -16 -24', '16 16 32', '500 450 80', 0, world);
};

void() contents =
{
	title("contents");
	// spec FTEBI-21.1, FTEBI-21.14, FTEBI-22.3
	print(ftos(pointcontents('64 64 64')), " ", ftos(pointcontents('64 64 -8')), " ");
	print(ftos(pointcontents('64 450 20')), " ", ftos(pointcontents('64 64 300')), " ");
	print(ftos(pointcontents('270 270 64')), " ", ftos(pointcontents('9000 0 0')), "\n");
	print(ftos((float)pointcontentsmask('64 64 64')), " ", ftos((float)pointcontentsmask('64 64 -8')), " ");
	print(ftos((float)pointcontentsmask('64 450 20')), " ", ftos((float)pointcontentsmask('270 270 64')), " ");
	print(ftos((float)pointcontentsmask('270 270 64', 0)), " ", ftos((float)pointcontentsmask('64 64 64', 0)), "\n");
};

void() entities =
{
	title("entities");
	wall = find(world, targetname, "wall");
	// spec FTEBI-21.8: a brush model, seen by a move that looks at entities and at brushes alone
	line('200 288 64', '400 288 64', 0, world); line('200 288 64', '400 288 64', 1, world);
	line('200 288 64', '400 288 64', 0, wall); line('270 270 64', '270 270 200', 0, world);
	thick('200 288 64', '-16 -16 -24', '16 16 32', '400 288 64', 0, world);
	box = boxed('200 100 24', SOLID_BBOX);
	// spec FTEBI-21.4, FTEBI-21.10: a box, which a move that looks at brushes alone goes through
	line('100 100 24', '300 100 24', 0, world); line('100 100 24', '300 100 24', 1, world);
	line('100 100 24', '300 100 24', 0, box); line('200 100 24', '300 100 24', 0, world);
	line('200 100 100', '200 100 0', 0, world); line('100 40 24', '300 160 24', 0, world);
	thick('100 100 24', '-16 -16 -24', '16 16 32', '300 100 24', 0, world);
	thick('100 131 24', '-16 -16 -24', '16 16 32', '300 131 24', 0, world);
	thick('100 132 24', '-16 -16 -24', '16 16 32', '300 132 24', 0, world);
	// spec FTEBI-21.10: a missile finds a monster wider than it is
	line('100 120 24', '300 120 24', 2, world);
	box.flags = FL_MONSTER;
	line('100 120 24', '300 120 24', 2, world); line('100 140 24', '300 140 24', 2, world);
	line('100 120 24', '300 120 24', 0, world);
	box.flags = 0;
	// spec FTEBI-21.10: its owner, and what it owns
	other_box = boxed('260 100 24', SOLID_SLIDEBOX);
	line('100 100 24', '400 100 24', 0, world);
	box.owner = other_box;
	line('200 100 24', '400 100 24', 0, box); line('400 100 24', '100 100 24', 0, other_box);
	box.owner = world;
	// spec FTEBI-21.11, FTEBI-21.13: the nearest of two
	line('400 100 24', '100 100 24', 0, world);
	// spec FTEBI-21.10: what is not solid, and what is a trigger
	box.solid = SOLID_TRIGGER; setorigin(box, box.origin);
	line('100 100 24', '400 100 24', 0, world);
	box.solid = SOLID_NOT; setorigin(box, box.origin);
	line('100 100 24', '400 100 24', 0, world);
	box.solid = SOLID_CORPSE; setorigin(box, box.origin);
	line('100 100 24', '400 100 24', 0, world);
	thick('100 100 24', '-16 -16 -24', '16 16 32', '400 100 24', 0, other_box);
	box.solid = SOLID_BBOX; setorigin(box, box.origin);
	// spec FTEBI-21.10: the two are in no dimension that they share
	box.dimension_solid = 1; other_box.dimension_hit = 2;
	line('200 160 24', '200 0 24', 0, other_box);
	other_box.dimension_hit = 3;
	line('200 160 24', '200 0 24', 0, other_box);
	// spec FTEBI-22.1: a line for `self`, one with a box, and a box that `tracearea` moves
	box.dimension_solid = 255; self = box;
	own_line('200 100 24', '400 100 24', 0); told();
	self = world;
	own_line('200 100 24', '400 100 24', 0); told();
	box_line('100 100 24', '400 100 24', 0, world, '-16 -16 -24', '16 16 32'); told();
	box_line('100 100 24', '400 100 24', 0, box, '-8 -8 -8', '8 8 8'); told();
	tracearea('100 100 24', '400 100 24', '-16 -16 -24', '16 16 32', 0, box); told();
	remove(other_box);
	remove(box);
	line('100 100 24', '400 100 24', 0, world);
};

void() shapes =
{
	title("shapes");
	box = boxed('200 100 24', SOLID_BBOX);
	// spec FTEBI-21.4: a box is met as one, whatever its shape as a mover
	box.geomtype = 3;
	line('100 100 24', '300 100 24', 0, world); line('100 112 24', '300 112 24', 0, world);
	line('200 100 100', '200 100 0', 0, world);
	remove(box);
	// spec FTEBI-21.8: a brush model that is turned
	wall.angles = '0 30 0';
	setorigin(wall, '100 0 0');
	line('100 385 64', '350 385 64', 0, world); line('191 200 64', '191 500 64', 0, world);
	line('250 385 64', '100 385 64', 0, world); line('191 385 200', '191 385 0', 0, world);
	thick('191 200 64', '-16 -16 -24', '16 16 32', '191 500 64', 0, world);
	wall.angles = '0 0 0';
	line('200 288 64', '500 288 64', 0, world);
	setorigin(wall, '0 0 0');
	// spec FTEBI-21.8: one that is water
	wall.skin = CONTENT_WATER;
	line('200 288 64', '500 288 64', 0, world);
	print(ftos(pointcontents('270 270 64')), "\n");
	wall.skin = 0;
};

.float impulse, hull;
.entity chain;

void() kinds =
{
	local entity e;
	title("kinds");
	box = boxed('200 100 24', SOLID_TRIGGER);
	other_box = boxed('260 100 24', SOLID_BBOX);
	// spec FTEBI-21.13: a trigger stops a move that asks for triggers, when it has the flag
	line('100 100 24', '400 100 24', 16, world);
	box.flags = FL_FINDABLE_NONSOLID;
	line('100 100 24', '400 100 24', 16, world); line('100 100 24', '400 100 24', 17, world);
	line('100 100 24', '400 100 24', 0, world);
	// spec FTEBI-21.13: and one that asks for everything, which may not be linked
	line('100 100 24', '400 100 24', 32, world); line('100 100 24', '400 100 24', 33, world);
	box.solid = SOLID_NOT; setorigin(box, box.origin);
	line('100 100 24', '400 100 24', 32, world); line('100 100 24', '400 100 24', 16, world);
	box.flags = 0;
	line('100 100 24', '400 100 24', 32, world);
	box.solid = SOLID_LADDER; setorigin(box, box.origin);
	line('100 100 24', '400 100 24', 0, world); line('100 100 24', '400 100 24', 32, world);
	box.solid = SOLID_CORPSE; setorigin(box, box.origin); other_box.solid = SOLID_SLIDEBOX;
	line('400 100 24', '100 100 24', 32, other_box);
	// spec FTEBI-21.13: one entity alone
	box.solid = SOLID_BBOX; setorigin(box, box.origin);
	other = other_box; line('100 100 24', '400 100 24', 256, world);
	other = box; line('100 100 24', '600 100 24', 256, world); line('100 200 24', '600 200 24', 256, world);
	other = world;
	// spec FTEBI-21.10: the map alone
	line('100 100 24', '600 100 24', 3, world);
	// spec FTEBI-21.13: what a move meets, in a chain
	line('100 100 24', '400 100 24', 128, world);
	for (e = trace_ent; e; e = e.chain)
		print(who(e), "\n");
	// spec FTEBI-21.9: the contents that stop a mover
	e = spawn(); e.hitcontentsmaski = 32;
	line('64 450 100', '64 450 -100', 0, e); line('100 100 24', '600 100 24', 0, e);
	e.hitcontentsmaski = 0; e.dphitcontentsmask = 2;
	line('64 450 100', '64 450 -100', 0, e);
	e.dphitcontentsmask = 4;
	line('100 100 24', '600 100 24', 0, e);
	// spec FTEBI-21.10: a point is not stopped by what it has no size against
	setsize(box, '0 0 0', '0 0 0'); setsize(e, '-8 -8 -8', '8 8 8'); e.dphitcontentsmask = 0;
	thick('100 100 24', '-8 -8 -8', '8 8 8', '240 100 24', 0, e);
	thick('100 100 24', '-8 -8 -8', '8 8 8', '240 100 24', 0, world);
	remove(e); remove(box); remove(other_box);
};

void() portals =
{
	title("portals");
	// spec FTEBI-21.12: a hole in the wall at the end of the room, which looks along x
	box = spawn(); box.solid = SOLID_PORTAL; box.impulse = 64;
	setsize(box, '-4 -32 -32', '4 32 32'); setorigin(box, '511 200 64');
	line('400 200 64', '600 200 64', 0, world); line('400 260 64', '600 260 64', 0, world);
	line('400 200 64', '440 200 64', 0, world); line('600 200 64', '400 200 64', 0, world);
	box.angles = '0 180 0';
	line('400 200 64', '600 200 64', 0, world); line('400 220 64', '600 220 90', 0, world);
	line('400 200 64', '514 200 64', 0, world); line('400 200 64', '514 290 64', 0, world);
	thick('400 200 64', '-16 -16 -24', '16 16 32', '600 200 64', 0, world);
	thick('400 210 64', '-16 -16 -24', '16 16 32', '600 230 64', 0, world);
	thick('400 250 64', '-16 -16 -24', '16 16 32', '600 250 64', 0, world);
	// spec FTEBI-21.12: one that lies on the wall, with a hole that leads on
	setsize(box, '0 -64 -64', '0 64 64'); setorigin(box, '512 200 64'); box.impulse = 128;
	line('400 200 64', '600 200 64', 0, world); line('400 200 64', '512 200 64', 0, world);
	line('400 200 64', '600 260 64', 0, world); line('400 230 64', '600 300 64', 0, world);
	line('400 240 64', '600 240 64', 0, world); line('600 200 64', '400 200 64', 0, world);
	line('400 200 64', '512.05 230 100', 0, world); line('400 238 64', '512.05 242 64', 0, world);
	line('511.99 200 64', '512.05 300 64', 0, world); line('511.99 200 64', '512.05 200 -90', 0, world);
	thick('400 200 64', '-16 -16 -24', '16 16 32', '600 200 64', 0, world);
	thick('400 214 64', '-16 -16 -24', '16 16 32', '600 220 64', 0, world);
	thick('400 214 64', '-16 -16 -24', '16 16 32', '512 220 64', 0, world);
	thick('496 200 64', '-16 -16 -24', '16 16 32', '500 300 64', 0, world);
	thick('500 200 64', '-16 -16 -24', '16 16 32', '500 300 64', 0, world);
	box.angles = '0 0 0';
	line('400 200 64', '600 200 64', 0, world); thick('400 200 64', '-16 -16 -24', '16 16 32', '600 200 64', 0, world);
	box.angles = '0 180 0'; box.impulse = 40;
	line('400 200 64', '600 200 64', 0, world); thick('400 200 64', '-16 -16 -24', '16 16 32', '600 200 64', 0, world);
	remove(box);
};

float touches;
void() touched = { touches++; print("touch ", ftos(self.health), " ", other == box ? "box" : "?", "\n"); };

void() triggers =
{
	local entity e;
	local float i;
	title("triggers");
	// spec FTEBI-21.6, FTEBI-21.7: the triggers that a mover is in, the last linked first
	for (i = 1; i < 4; i++)
	{
		e = spawn(); e.solid = SOLID_TRIGGER; e.health = i; e.touch = touched; e.classname = "trigger";
		setsize(e, '-20 -20 -20', '20 20 20'); setorigin(e, '100 200 40');
	}
	box = boxed('400 100 24', SOLID_SLIDEBOX);
	print("away\n"); touchtriggers(box);
	print("beside\n"); touchtriggers(box, '139 200 24');
	print("in\n"); touchtriggers(box, '130 200 24');
	while ((e = find(world, classname, "trigger"))) remove(e);
	// spec FTEBI-21.7: a trigger that is as its brush model, which is only part of its box
	e = spawn(); e.solid = SOLID_BSPTRIGGER; e.health = 9; e.touch = touched; e.classname = "trigger";
	setmodel(e, wall.model); setorigin(e, '-150 -88 0'); e.modelindex = wall.modelindex;
	print("beside\n"); touchtriggers(box, '160 200 24');
	print("in\n"); touchtriggers(box, '146 200 24');
	// spec FTEBI-21.10: a trigger and a mover that share no dimension
	e.dimension_hit = 2; box.dimension_solid = 1;
	print("apart\n"); touchtriggers(box, '146 200 24');
	remove(e);
	remove(box);
};

void() test =
{
	the_map(); contents(); entities(); shapes(); kinds(); portals(); triggers();
};
