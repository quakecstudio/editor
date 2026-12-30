// SPDX-License-Identifier: GPL-3.0-or-later
// Points and boxes moved through the room and past its entities, and what is at a point.

const float SOLID_NOT = 0, SOLID_TRIGGER = 1, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3, SOLID_CORPSE = 5;
const float MOVETYPE_STEP = 4;
const float FL_MONSTER = 32, FL_ONGROUND = 512, FL_PARTIALGROUND = 1024;
const float CONTENT_WATER = -3;

float trace_endcontentsf;
float trace_endcontentsi;
float trace_surfaceflagsf;
float trace_dphitcontents;
string trace_surfacename;
.float dimension_solid, dimension_hit, skin, geomtype;
.float hitcontentsmaski;
.vector gravitydir;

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
	remove(other_box);
	remove(box);
	line('100 100 24', '400 100 24', 0, world);
};

void() shapes =
{
	title("shapes");
	box = boxed('200 100 24', SOLID_BBOX);
	// spec FTEBI-21.4: a capsule
	box.geomtype = 1;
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

float touches;
void() touched = { touches++; print("touch ", ftos(self.health), " ", other == box ? "box" : "?", "\n"); };
void() goes = { touches++; print("goes\n"); remove(other); };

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
	box.movetype = MOVETYPE_STEP; box.flags = FL_ONGROUND | FL_PARTIALGROUND;
	print("away\n");
	self = box;
	setorigin(box, '140 200 24');
	print("beside ", ftos(walkmove(180, 2)), "\n");
	print("in ", ftos(walkmove(180, 8)), " ", vtos(box.origin), "\n");
	while ((e = find(world, classname, "trigger"))) remove(e);
	self = world;
	remove(box);
};

void() test =
{
	// FTE reads the settings of a move after the level's first two frames.
	sleep(0.4);
	the_map(); contents(); entities(); shapes(); triggers();
};
