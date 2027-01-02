// SPDX-License-Identifier: GPL-3.0-or-later
// Moves that meet a model itself, and not the box around it.
// Each builtin is found by its name (FTEBI-1.4).
void(string text,...) print = #0;
string(string fmt, ...) sprintf = #0;
string(vector) vtos = #0;
string(float) ftos = #0;
void(vector v1, vector v2, float flags, entity ent) traceline = #0;
void(vector start, vector mins, vector maxs, vector end, float nomonsters, entity ent) tracebox = #0;
void(entity ent, string mname) setmodel = #0;
void(entity e, vector min, vector max) setsize = #0;
void(entity ent, vector neworg) setorigin = #0;
void(string mname) precache_model = #0;
entity() spawn = #0;
float(float modlindex, optional float useabstransforms) skel_create = #0;
float(float skel, entity ent, float modelindex, float retainfrac, float firstbone, float lastbone, optional float addfrac) skel_build = #0;
void(float skel, float bonenum, vector org, optional vector fwd, optional vector right, optional vector up) skel_set_bone = #0;

const float SOLID_BBOX = 2, SOLID_BSP = 4, SOLID_TRIGGER = 1, SOLID_CORPSE = 5;
const float MOVETYPE_NONE = 0, MOVETYPE_PUSH = 7;
const float MOVE_NORMAL = 0, MOVE_HITMODEL = 4;

float trace_endcontentsf;
float trace_surfaceflagsf;
float trace_dphitcontents;
float trace_dphitq3surfaceflags;
string trace_surfacename;
string trace_dphittexturename;
int trace_surface_id;
int trace_bone_id;
int trace_triangle_id;
int trace_brush_id;
int trace_brush_faceid;
.float frame1time;
.float skeletonindex;

entity stood;

void(string s) title = { print("== ", s, "\n"); };

string(int i) whole = { return sprintf("%i", i); };

void(string name) told =
{
	print("  ", name, " ", sprintf("%.4f", trace_fraction), " ");
	if (trace_ent != stood)
	{
		print("past\n");
		return;
	}
	print(vtos(trace_endpos - stood.origin), " ", vtos(trace_plane_normal), " ");
	print(sprintf("%.3f", trace_plane_dist), trace_allsolid ? " all solid" : "", trace_startsolid ? " starts solid" : "");
	print(" ", ftos(trace_endcontentsf), " ", ftos(trace_dphitcontents), " ", ftos(trace_surfaceflagsf), " ");
	print(ftos(trace_dphitq3surfaceflags), "\n");
	print("  - surface ", whole(trace_surface_id), " bone ");
	print(whole(trace_bone_id), " triangle ");
	print(whole(trace_triangle_id), " brush ", whole(trace_brush_id), " side ", whole(trace_brush_faceid));
	print(" <", trace_surfacename, "> <", trace_dphittexturename, ">\n");
};

void(string name, vector from, vector to, float how) shoot =
{
	traceline(stood.origin + from, stood.origin + to, how, self);
	told(name);
};

void(string name, vector from, vector to, vector least, vector most) push =
{
	tracebox(stood.origin + from, least, most, stood.origin + to, MOVE_HITMODEL, self);
	told(name);
};

// From every side at the middle of what the model is, and past it.
void(float how) around =
{
	shoot("east", '60 1.5 3', '-60 1.7 3.2', how);
	shoot("west", '-60 1.5 3', '60 1.7 3.2', how);
	shoot("north", '1.5 60 3', '1.7 -60 3.2', how);
	shoot("south", '1.5 -60 3', '1.7 60 3.2', how);
	shoot("above", '1.5 1.2 60', '1.7 1.4 -60', how);
	shoot("below", '1.5 1.2 -60', '1.7 1.4 60', how);
	shoot("aslant", '40 30 25', '-37 -28 -17', how);
	shoot("in the box", '14 14 14', '15 12 -30', how);
};

void(string name, float sort) put =
{
	setmodel(stood, name);
	setsize(stood, '-20 -20 -20', '20 20 20');
	stood.solid = sort;
	stood.movetype = (sort == SOLID_BSP) ? MOVETYPE_PUSH : MOVETYPE_NONE;
	stood.angles = '0 0 0';
	stood.frame = 0;
	stood.frame1time = 0;
	stood.skin = 0;
	stood.skeletonindex = 0;
	setorigin(stood, '256 256 128');
};

void(string name) meet =
{
	title(name);
	put(name, SOLID_BBOX);
	// spec FTEBI-46.1
	shoot("the box", '60 1.5 3', '-60 1.7 3.2', MOVE_NORMAL);
	around(MOVE_HITMODEL);
	// spec FTEBI-46.2
	push("a small box", '60 1.5 3', '-60 1.7 3.2', '-1 -2 -3', '3 2 1');
	push("a player down", '3 2 80', '3.5 2.5 -40', '-16 -16 -24', '16 16 32');
	push("a player along", '80 2 10', '-80 2.5 12', '-16 -16 -24', '16 16 32');
};

void(string name) turned =
{
	print(name, " turned\n");
	put(name, SOLID_BBOX);
	stood.angles = '25 40 10';
	around(MOVE_HITMODEL);
};

void(string name, float shown, float when) posed =
{
	print(name, " frame ", ftos(shown), " at ", ftos(when), "\n");
	put(name, SOLID_BBOX);
	stood.frame = shown;
	stood.frame1time = when;
	around(MOVE_HITMODEL);
};

// spec FTEBI-46.5
void(string name) as_map =
{
	print(name, " as a part of the map\n");
	put(name, SOLID_BSP);
	around(MOVE_NORMAL);
	shoot("asked for", '60 1.5 3', '-60 1.7 3.2', MOVE_HITMODEL);
	stood.angles = '25 40 10';
	shoot("turned", '60 1.5 3', '-60 1.7 3.2', MOVE_NORMAL);
	stood.angles = '0 0 0';
	stood.skin = -3;
	shoot("as water", '60 1.5 3', '-60 1.7 3.2', MOVE_NORMAL);
	stood.skin = -2;
	shoot("as solid", '60 1.5 3', '-60 1.7 3.2', MOVE_NORMAL);
};

string names[] = {
	"models/quake.mdl", "models/bones.iqm", "models/solid.iqm", "models/life.mdl"
};

void() test =
{
	for (float i = 0; i < names.length; i++)
		precache_model(names[i]);
	stood = spawn();
	self = spawn();
	for (float i = 0; i < names.length; i++)
		meet(names[i]);
	title("turned");
	for (float i = 0; i < names.length - 1; i++)
		turned(names[i]);
	title("posed");
	posed("models/quake.mdl", 1, 0.1);
	posed("models/quake.mdl", 9, 0.35);
	posed("models/bones.iqm", 0, 0.15);
	posed("models/bones.iqm", 1, 0.25);
	posed("models/life.mdl", 1, 0.2);
	posed("models/life.mdl", 0, 0.15);
	title("a part of the map");
	for (float i = 0; i < names.length; i++)
		as_map(names[i]);
	title("others");
	put("models/life.mdl", SOLID_BBOX);
	stood.skeletonindex = skel_create(stood.modelindex);
	skel_build(stood.skeletonindex, stood, stood.modelindex, 0, 0, 0);
	skel_set_bone(stood.skeletonindex, 1, '0 0 9');
	around(MOVE_HITMODEL);
	put("models/quake.mdl", SOLID_CORPSE);
	shoot("a corpse", '60 1.5 3', '-60 1.7 3.2', MOVE_HITMODEL);
	put("models/quake.mdl", SOLID_TRIGGER);
	shoot("a trigger", '60 1.5 3', '-60 1.7 3.2', MOVE_HITMODEL);
	stood.modelindex = 0;
	stood.solid = SOLID_BBOX;
	setsize(stood, '-20 -20 -20', '20 20 20');
	shoot("no model", '60 1.5 3', '-60 1.7 3.2', MOVE_HITMODEL);
};
