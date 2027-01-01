// SPDX-License-Identifier: GPL-3.0-or-later
// What a program sees of the server with id's own builtins, which FTE has by the same numbers.
// Each number is printed whole: how `ftos` writes a fraction is FTE's own.
void(entity e, vector min, vector max) setsize = #4;
void(entity e, vector o) setorigin = #2;
entity() spawn = #14;
void(entity e) remove = #15;
vector(vector v) normalize = #9;
float(vector v) vlen = #12;
float(vector v) vectoyaw = #13;
vector(vector v) vectoangles = #51;
void(vector v1, vector v2, float nomonsters, entity e) traceline = #16;
entity(entity start, .string field, string match) find = #18;
void(string s) dprint = #25;
string(float f) ftos = #26;
float(float v) rint = #36;
float(float v) call_floor = #37;
float(float v) call_ceil = #38;
float(vector v) pointcontents = #41;
float(string s) cvar = #45;
entity(entity e) nextent = #47;

void(string name, float n) number = { dprint(name); dprint(" "); dprint(ftos(n)); dprint("\n"); };
// `v` in the 32nds of a unit that a trace stops short by.
void(string name, vector v) place = {
	dprint(name); dprint(" "); dprint(ftos(rint(v_x * 32))); dprint(" ");
	dprint(ftos(rint(v_y * 32))); dprint(" "); dprint(ftos(rint(v_z * 32))); dprint("\n");
};

// With no such function id's server frees the world, which nothing then hits.
void() worldspawn = {};

void() test =
{
	local entity e, wall;
	number("rint", rint(2.5)); number("rint", rint(-2.5)); number("floor", call_floor(-2.1)); number("ceil", call_ceil(-2.7));
	number("vlen", vlen('3 4 0')); place("normalize", normalize('0 0 5'));
	number("yaw", vectoyaw('0 -1 0')); place("angles", vectoangles('0 0 1'));
	number("open", pointcontents('64 64 64')); number("solid", pointcontents('-8 64 64'));
	number("water", pointcontents('64 448 24')); number("gravity", cvar("sv_gravity"));
	traceline('64 64 64', '64 64 -100', 1, world);
	number("fraction", rint(trace_fraction * 100000)); place("end", trace_endpos); place("normal", trace_plane_normal);
	wall = find(world, targetname, "wall");
	// id's trace that passes the world by passes by all that the world owns, so this passes by `e`.
	e = spawn();
	traceline('200 288 64', '400 288 64', 0, e);
	place("wall end", trace_endpos); number("wall hit", trace_ent == wall);
	setsize(e, '-16 -16 -24', '16 16 32'); setorigin(e, '100 100 24');
	place("absmin", e.absmin); place("absmax", e.absmax); place("size", e.size);
	number("next", nextent(wall) == world); remove(e);
};
