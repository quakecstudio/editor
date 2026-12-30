// SPDX-License-Identifier: GPL-3.0-or-later
// Brushes and curved patches that a program adds to the map, looks at, moves against and removes.

const float SOLID_BSP = 4;
const float MOVETYPE_PUSH = 7;
const float MOVE_OTHERONLY = 256;
const int CONTENTS_SOLID = 1i, CONTENTS_WATER = 32i, CONTENTS_CLIP = 65536i;

int trace_brush_id;
int trace_brush_faceid;
float trace_endcontentsf;
.float geomtype;

brushface_t sides[16];
brushface_t seen[16];
vector corners[16];
patchvert_t points[25];
patchvert_t mesh[400];

void(string s) title = { print("== ", s, "\n"); };

string(int i) whole = { return sprintf("%i", i); };

void(int n, string name, vector normal, float dist) side =
{
	sides[n].shadername = name;
	sides[n].planenormal = normal;
	sides[n].planedist = dist;
	sides[n].sdir = '1 0 0';
	sides[n].sbias = n;
	sides[n].tdir = '0 -1 0';
	sides[n].tbias = 0.5;
};

void(vector low, vector high) cube =
{
	side(0, "wall", '1 0 0', high_x);
	side(1, "wall", '-1 0 0', -low_x);
	side(2, "wall", '0 1 0', high_y);
	side(3, "wall", '0 -1 0', -low_y);
	side(4, "top", '0 0 1', high_z);
	side(5, "foot", '0 0 -1', -low_z);
};

void(float map, int id) shown =
{
	int contents = 77i;
	int count = brush_get(map, id, seen, 16i, &contents);
	print("  brush ", whole(count), " faces, contents ", whole(contents), "\n");
	for (int i = 0i; i < count; i++)
	{
		print("  ", seen[i].shadername, " ", vtos(seen[i].planenormal), " ");
		print(sprintf("%.3f", seen[i].planedist), " ", vtos(seen[i].sdir), " ", ftos(seen[i].sbias), " ");
		print(vtos(seen[i].tdir), " ", ftos(seen[i].tbias), "\n");
	}
};

void(int count) cornered =
{
	print("  ", whole(count), ":");
	for (int i = 0i; i < count; i++)
		print(" ", sprintf("%.4v", corners[i]));
	print("\n");
};

void() told =
{
	print("  ", sprintf("%.5f", trace_fraction), " ", sprintf("%.3v", trace_endpos), " ");
	print(sprintf("%.4v", trace_plane_normal), " ", sprintf("%.3f", trace_plane_dist));
	print(trace_allsolid ? " all solid" : "", trace_startsolid ? " starts solid" : "");
	print(trace_ent == world ? " world" : " another", " ", ftos(trace_endcontentsf), " ");
	print("brush ", whole(trace_brush_id), " face ", whole(trace_brush_faceid), "\n");
};

void(vector from, vector to) line = { traceline(from, to, 0, world); told(); };

void(vector from, vector to) thick =
{
	tracebox(from, '-16 -16 -24', '16 16 32', to, 0, world);
	told();
};

void() making =
{
	title("making");
	// spec FTEBI-45.3
	brush_delete(1, 5i);
	print("ground ", ftos(terrain_edit(1, '0 0 0', 64, 8)), "\n");
	shown(1, 1i);
	// spec FTEBI-45.2
	cube('200 200 40', '264 264 104');
	int first = brush_create(1, sides, 6i, CONTENTS_SOLID);
	print("first ", whole(first), "\n");
	// spec FTEBI-45.4
	shown(1, first);
	print("counted ", whole(brush_get(1, first, __NULL__, 0i, __NULL__)), "\n");
	print("two of them ", whole(brush_get(1, first, seen, 2i, __NULL__)), "\n");
	print("none of them ", whole(brush_get(1, first, seen, 0i, __NULL__)), "\n");
	shown(1, 99i);
	shown(0, first);
	shown(200, first);
	// A face twice, and one that the others cut away.
	side(6, "again", '1 0 0', 264);
	side(7, "far", '0 0 1', 500);
	int second = brush_create(1, sides, 8i, CONTENTS_WATER, first);
	print("second ", whole(second), "\n");
	shown(1, first);
	shown(1, second);
	side(4, "slope", normalize('1 0 2'), 200);
	int third = brush_create(1, sides, 6i, CONTENTS_CLIP);
	print("third ", whole(third), "\n");
	shown(1, third);
	print("open ", whole(brush_create(1, sides, 3i, CONTENTS_SOLID)), "\n");
	print("no faces ", whole(brush_create(1, sides, 0i, CONTENTS_SOLID, third)), "\n");
	shown(1, third);
	print("no such model ", whole(brush_create(150, sides, 6i, CONTENTS_SOLID)), "\n");
	brush_delete(1, second);
	shown(1, second);
	brush_delete(1, second);
	print("next ", whole(brush_create(1, sides, 6i, CONTENTS_SOLID, 500i)), "\n");
	brush_delete(1, 5i);
	brush_delete(1, 4i);
};

void() shapes =
{
	title("shapes");
	cube('200 200 40', '264 264 104');
	side(4, "slope", normalize('1 0 2'), 200);
	// spec FTEBI-45.5
	for (int i = 0i; i < 8i; i++)
		cornered(brush_calcfacepoints(i, sides, 6i, corners, 16i));
	corners[1] = '7 7 7';
	print("asked for one: ", whole(brush_calcfacepoints(1i, sides, 6i, corners, 1i)), " ");
	print(vtos(corners[0]), " ", vtos(corners[1]), "\n");
	side(6, "again", '1 0 0', 264);
	print("again ", whole(brush_calcfacepoints(7i, sides, 7i, corners, 16i)), "\n");
	cube('100.0004 100.25 40', '131.9996 130 70.1');
	cornered(brush_calcfacepoints(1i, sides, 6i, corners, 16i));
	// spec FTEBI-45.6
	cube('200 200 40', '264 264 104');
	int id = brush_create(1, sides, 6i, CONTENTS_SOLID);
	cornered(brush_getfacepoints(1, id, 0i, corners, 16i));
	cornered(brush_getfacepoints(1, id, 0i, corners, 1i));
	cornered(brush_getfacepoints(1, id, 0i, corners, 0i));
	cornered(brush_getfacepoints(1, id, 1i, corners, 16i));
	cornered(brush_getfacepoints(1, id, 6i, corners, 3i));
	cornered(brush_getfacepoints(1, id, 7i, corners, 16i));
	cornered(brush_getfacepoints(1, 99i, 1i, corners, 16i));
	// spec FTEBI-45.7
	print("selected ", ftos(brush_selected(1, id, 0i, -1)), "\n");
	print("no brush ", ftos(brush_selected(1, 99i, 0i, 1)), "\n");
	brush_delete(1, id);
};

vector normals[6];
float dists[6];
int ids[8];
int faces[8];

void(int planes, int most) found =
{
	ids[0] = ids[1] = ids[2] = -1i;
	faces[0] = faces[1] = 9i;
	int count = brush_findinvolume(1, normals, dists, planes, ids, faces, most);
	print("  ", whole(count), ": ", whole(ids[0]), " ", whole(ids[1]), " ", whole(ids[2]));
	print(" ", whole(faces[0]), " ", whole(faces[1]), "\n");
};

void() finding =
{
	title("finding");
	// spec FTEBI-45.7
	cube('100 100 0', '132 132 32');
	int first = brush_create(1, sides, 6i, CONTENTS_SOLID);
	cube('200 100 0', '232 132 32');
	int second = brush_create(1, sides, 6i, CONTENTS_SOLID);
	cube('300 100 0', '332 132 32');
	int third = brush_create(1, sides, 6i, CONTENTS_SOLID);
	print(whole(first), " ", whole(second), " ", whole(third), "\n");
	normals[0] = '1 0 0';
	dists[0] = 201;
	normals[1] = '-1 0 0';
	dists[1] = -131;
	found(1i, 8i);
	found(2i, 8i);
	found(0i, 8i);
	found(0i, 2i);
	dists[0] = 200;
	found(1i, 8i);
	brush_delete(1, first);
	found(0i, 8i);
	print("no faces ", whole(brush_findinvolume(1, normals, dists, 0i, ids, __NULL__, 8i)), "\n");
	brush_delete(1, second);
	brush_delete(1, third);
	found(0i, 8i);
};

void() meeting =
{
	title("meeting");
	// spec FTEBI-45.9
	cube('200 200 40', '264 264 104');
	int id = brush_create(1, sides, 6i, CONTENTS_SOLID);
	print("brush ", whole(id), "\n");
	line('100 230 60', '400 230 60');
	line('400 230 60', '100 230 60');
	line('230 230 200', '230 230 10');
	line('230 230 60', '400 230 60');
	line('100 100 60', '100 400 60');
	line('100 230 60', '200 230 60');
	line('200 100 60', '200 400 60');
	thick('100 230 60', '400 230 60');
	thick('230 230 200', '230 230 10');
	thick('190 230 60', '190 400 60');
	thick('184 100 60', '184 400 60');
	print("inside ", ftos(pointcontents('230 230 60')), "\n");
	print("outside ", ftos(pointcontents('230 230 160')), "\n");
	brush_delete(1, id);
	line('100 230 60', '400 230 60');
	print("gone ", ftos(pointcontents('230 230 60')), "\n");
	// A slope has a side at its box's edges, which a box meets first.
	side(4, "slope", normalize('1 0 2'), 200);
	id = brush_create(1, sides, 6i, CONTENTS_SOLID);
	line('250 230 250', '250 230 10');
	thick('250 230 200', '250 230 40');
	thick('400 230 120', '100 230 120');
	entity e = spawn();
	setsize(e, '-16 -16 -24', '16 16 32');
	e.geomtype = 3;
	tracebox('400 230 120', '-16 -16 -24', '16 16 32', '100 230 120', 0, e);
	told();
	tracebox('250 230 200', '-16 -16 -24', '16 16 32', '250 230 40', 0, e);
	told();
	brush_delete(1, id);
	// Two brushes: the nearer one stops a move, whichever was made first.
	cube('300 200 40', '320 264 104');
	int far = brush_create(1, sides, 6i, CONTENTS_SOLID);
	cube('200 200 40', '220 264 104');
	int near = brush_create(1, sides, 6i, CONTENTS_SOLID);
	print("brushes ", whole(far), " ", whole(near), "\n");
	line('100 230 60', '400 230 60');
	line('400 230 60', '100 230 60');
	brush_delete(1, far);
	brush_delete(1, near);
	// The map as an entity that has been moved has its brushes too, which do not turn with it.
	cube('200 200 40', '264 264 104');
	id = brush_create(1, sides, 6i, CONTENTS_SOLID);
	entity turned = spawn();
	turned.solid = SOLID_BSP;
	turned.movetype = MOVETYPE_PUSH;
	setmodel(turned, "maps/room.bsp");
	turned.angles = '0 90 0';
	setorigin(turned, '2000 0 0');
	other = turned;
	traceline('1770 100 60', '1770 400 60', MOVE_OTHERONLY, world);
	told();
	traceline('2100 230 60', '2400 230 60', MOVE_OTHERONLY, world);
	told();
	tracebox('1770 100 60', '-16 -16 -24', '16 16 32', '1770 400 60', MOVE_OTHERONLY, world);
	told();
	remove(turned);
	brush_delete(1, id);
	// Water stops nothing.
	int pool = brush_create(1, sides, 6i, CONTENTS_WATER);
	line('100 230 60', '400 230 60');
	print("in water ", ftos(pointcontents('210 230 60')), "\n");
	brush_delete(1, pool);
	remove(e);
};

void(int count, patchvert_t *all, int most) pointed =
{
	print("  ", whole(count), ":");
	for (int i = 0i; i < most; i++)
	{
		if (!(i & 3i))
			print("\n  ");
		print(" (", sprintf("%.4v", all[i].xyz), " ", sprintf("%.3v", all[i].rgb), " ");
		print(sprintf("%.3f", all[i].a), " ", sprintf("%.4f", all[i].s), " ", sprintf("%.4f", all[i].t), ")");
	}
	print("\n");
};

void(patchinfo_t *info) informed =
{
	print("  ", info->shadername, " contents ", whole(info->contents), " ", whole(info->cpwidth), " by ");
	print(whole(info->cpheight), " pieces ", whole(info->tesswidth), " ", whole(info->tessheight), " ");
	print(vtos(info->texinfo), "\n");
};

void(float height) arch =
{
	for (int i = 0i; i < 9i; i++)
	{
		float x = i % 3i;
		float y = i / 3i;
		points[i].xyz = '200 200 40' + x * '32 0 0' + y * '0 32 0' + (x == 1 ? height : 0) * '0 0 1';
		points[i].rgb = '0 1 1' + x * '0.5 0 0';
		points[i].a = 1;
		points[i].s = x;
		points[i].t = y;
	}
};

void() curves =
{
	title("curves");
	patchinfo_t info, given;
	arch(64);
	info.shadername = "curved";
	info.contents = CONTENTS_SOLID;
	info.cpwidth = 3i;
	info.cpheight = 3i;
	info.tesswidth = 2i;
	info.tessheight = 1i;
	info.texinfo = '1 2 3';
	// spec FTEBI-45.8
	given = info;
	pointed(patch_evaluate(points, mesh, 400i, &given), mesh, 6i);
	informed(&given);
	given = info;
	print("counted ", whole(patch_evaluate(points, __NULL__, 400i, &given)), "\n");
	informed(&given);
	given = info;
	print("four ", whole(patch_evaluate(points, mesh, 4i, &given)), "\n");
	given = info;
	given.tesswidth = given.tessheight = -1i;
	print("smooth ", whole(patch_evaluate(points, mesh, 400i, &given)), "\n");
	informed(&given);
	pointed(5i, mesh, 5i);
	int id = patch_create(1, 0i, points, info);
	print("patch ", whole(id), "\n");
	pointed(patch_getcp(1, id, mesh, 400i, &given), mesh, 9i);
	informed(&given);
	print("counted ", whole(patch_getcp(1, id, __NULL__, 0i, __NULL__)), "\n");
	print("two ", whole(patch_getcp(1, id, mesh, 2i, __NULL__)), "\n");
	pointed(patch_getmesh(1, id, mesh, 400i, &given), mesh, 6i);
	informed(&given);
	print("counted ", whole(patch_getmesh(1, id, __NULL__, 0i, __NULL__)), "\n");
	print("as a brush ", whole(brush_get(1, id, seen, 16i, __NULL__)), "\n");
	print("no patch ", whole(patch_getcp(1, 99i, mesh, 400i, &given)), "\n");
	informed(&given);
	cornered(brush_getfacepoints(1, id, 0i, corners, 16i));
	cornered(brush_getfacepoints(1, id, 1i, corners, 16i));
	cornered(brush_getfacepoints(1, id, 4i, corners, 16i));
	cornered(brush_getfacepoints(1, id, 4i, corners, 2i));
	cornered(brush_getfacepoints(1, id, 5i, corners, 16i));
	// spec FTEBI-45.9
	line('210 230 200', '210 230 10');
	line('232 230 10', '232 230 200');
	thick('100 230 60', '400 230 60');
	print("inside ", ftos(pointcontents('232 230 50')), "\n");
	info.tesswidth = info.tessheight = 0i;
	int flat = patch_create(1, id, points, info);
	print("flat ", whole(flat), "\n");
	print("replaced ", whole(patch_getcp(1, id, mesh, 400i, __NULL__)), "\n");
	print("mesh ", whole(patch_getmesh(1, flat, mesh, 400i, &given)), "\n");
	informed(&given);
	line('210 230 200', '210 230 10');
	brush_delete(1, flat);
	print("removed ", whole(patch_getcp(1, flat, mesh, 400i, __NULL__)), "\n");
};

void() test =
{
	making();
	shapes();
	finding();
	meeting();
	curves();
};
