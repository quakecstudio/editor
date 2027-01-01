// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that look at the map: the faces of brush models, what can be seen, and the console's
// names (FTEBI-20). A dedicated server loads no textures.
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
float(float) rint = #0;
float(entity e, float s) getsurfacenumpoints = #0;
vector(entity e, float s, float n) getsurfacepoint = #0;
vector(entity e, float s) getsurfacenormal = #0;
string(entity e, float s) getsurfacetexture = #0;
float(entity e, vector p) getsurfacenearpoint = #0;
vector(entity e, float s, vector p) getsurfaceclippedpoint = #0;
vector(entity e, float s, float n, float a) getsurfacepointattribute = #0;
float(entity e, float s) getsurfacenumtriangles = #0;
vector(entity e, float s, float n) getsurfacetriangle = #0;
float(vector viewpos, entity ent) checkpvs = #0;
float(string name) checkcommand = #0;
float(optional float forcestate) physics_supported = #0;
void(entity e, float physics_enabled) physics_enable = #0;
void(entity e, vector force, vector relative_ofs) physics_addforce = #0;
void(entity e, vector torque) physics_addtorque = #0;

entity wall;

void(float n) line = { print(ftos(n), "\n"); };
void(vector v) three = { print(vtos(v), "\n"); };

// A point to a hundredth, so that the last bits of a square root do not show.
void(vector v) near = { three([rint(v_x * 100), rint(v_y * 100), rint(v_z * 100)]); };

void(entity e, float s) face =
{
	local float i;
	print("face ", ftos(s), " ", ftos(getsurfacenumpoints(e, s)), "\n");
	// spec FTEBI-20.1: the corners of a face
	for (i = 0; i <= getsurfacenumpoints(e, s); i++)
		three(getsurfacepointattribute(e, s, i, 0));
	three(getsurfacepoint(e, s, 1)); three(getsurfacenormal(e, s));
	// spec FTEBI-20.2: the triangles of a face
	line(getsurfacenumtriangles(e, s));
	for (i = 0; i <= getsurfacenumtriangles(e, s); i++)
		three(getsurfacetriangle(e, s, i));
	// spec FTEBI-20.3: what a corner has
	for (i = 1; i < 8; i++)
		if (i != 4)
		near(getsurfacepointattribute(e, s, 1, i) * 100);
};

void(entity e, vector at) nearest =
{
	local float s;
	s = getsurfacenearpoint(e, at);
	print(vtos(at), " ", ftos(s), " "); near(getsurfaceclippedpoint(e, s, at));
};

void() faces =
{
	local float i, n;
	local entity none;
	print("faces\n");
	for (n = 0; getsurfacenumpoints(world, n) > 0; n++) {}
	line(n);
	for (i = 0; i < 6; i++)
		face(wall, i);
	face(world, 0); face(world, n - 1);
	// spec FTEBI-20.5: a face that the model does not have
	face(wall, 6);
	print("[", getsurfacetexture(world, -100), "]\n");
	none = spawn();
	face(none, 0); line(getsurfacenearpoint(none, '0 0 0')); three(getsurfaceclippedpoint(none, 0, '1 2 3'));
	remove(none);
};

void() places =
{
	print("places\n");
	// spec FTEBI-20.4: the face that is nearest to a point
	nearest(wall, '272 288 128'); nearest(wall, '272 288 100'); nearest(wall, '300 288 64'); nearest(wall, '240 200 64');
	nearest(wall, '272 288 64'); nearest(wall, '0 0 0'); nearest(wall, '290 322 98');
	nearest(world, '100 100 10'); nearest(world, '5 200 100'); nearest(world, '400 400 70');
};

void() seen =
{
	local entity e;
	print("seen\n");
	e = spawn();
	// spec FTEBI-20.6: an entity that a place sees
	line(checkpvs('64 64 32', e));
	setmodel(e, wall.model); setsize(e, '-16 -16 -24', '16 16 32'); setorigin(e, '200 200 40');
	line(checkpvs('64 64 32', e)); line(checkpvs('4000 0 0', e)); line(checkpvs('64 64 32', wall));
	remove(e);
};

void() names =
{
	print("names\n");
	// spec FTEBI-20.7: a command, a setting, and no such name
	line(checkcommand("map")); line(checkcommand("MAP")); line(checkcommand("sv_gravity")); line(checkcommand("no_such_thing"));
	line(checkcommand("")); line(checkcommand("echo"));
	// spec FTEBI-20.8: no bodies
	line(physics_supported()); line(physics_supported(1)); physics_enable(wall, 1);
	physics_addforce(wall, '1 0 0', '0 0 0'); physics_addtorque(wall, '1 0 0');
};

void() test =
{
	wall = find(world, targetname, "wall");
	faces(); places(); seen(); names();
};
