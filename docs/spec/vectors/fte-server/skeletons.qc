// SPDX-License-Identifier: GPL-3.0-or-later
// Skeletons that a program builds, turns and gives to entities, and entities held by tags.
// Each builtin is found by its name (FTEBI-1.4).
typedef struct
{
	int sourcemodelindex;
	int reserved;
	int firstbone;
	int lastbone;
	float prescale;
	float scale[4];
	int animation[4];
	float animationtime[4];
	float subblend[2];
	float controllers[5];
} skelblend_t;
void(string name, string value) cvar_set = #0;
void(string text,...) print = #0;
string(vector) vtos = #0;
string(float) ftos = #0;
float(float skel) skel_get_numbones = #0;
vector(float skel, float bonenum) skel_get_bonerel = #0;
float(float modlindex, optional float useabstransforms) skel_create = #0;
float(float skel, entity ent, float modelindex, float retainfrac, float firstbone, float lastbone, optional float addfrac) skel_build = #0;
string(float skel, float bonenum) skel_get_bonename = #0;
float(float skel, float bonenum) skel_get_boneparent = #0;
float(float skel, int numblends, skelblend_t *weights, int structsize) skel_build_ptr = #0;
string(string s, ...) strcat = #0;
string(int) itos = #0;
vector(float skel, float bonenum) skel_get_boneabs = #0;
void(vector vang) makevectors = #0;
void(float skel, float bonenum, vector org, optional vector fwd, optional vector right, optional vector up) skel_set_bone = #0;
void(float skel, float bonenum, vector org, optional vector fwd, optional vector right, optional vector up) skel_premul_bone = #0;
void(float skel, float bonenum, vector org, optional vector fwd, optional vector right, optional vector up) skel_postmul_bone = #0;
void(float skel, float startbone, float endbone, vector org, optional vector fwd, optional vector right, optional vector up) skel_premul_bones = #0;
void(float skeldst, float skelsrc, float startbone, float entbone) skel_copybones = #0;
float*(float skel) skel_mmap = #0;
float(entity skelent, string dollcmd, float animskel) skel_ragupdate = #0;
float(float skel, string tagname) skel_find_bone = #0;
entity() spawn = #0;
void(entity ent, string mname) setmodel = #0;
void(entity ent, vector neworg) setorigin = #0;
vector(entity ent, float tagindex) gettaginfo = #0;
void(entity ent, float bonenum, vector org, optional vector angorfwd, optional vector right, optional vector up) skel_set_bone_world = #0;
void(entity e, entity tagentity, string tagname) setattachment = #0;
float(entity ent, string tagname) gettagindex = #0;
void(float skel) skel_delete = #0;
void(string mname) precache_model = #0;
float(string modelname, optional float queryonly) getmodelindex = #0;

.float frame1time;
.float baseframe;
.float basebone;
.float skeletonindex;
.entity tag_entity;
.float tag_index;

entity shower;
float moving;
float aiming;

void(string name, vector place) told =
{
	print("  ", name, " ", vtos(place), " ", vtos(v_forward), " ");
	print(vtos(v_right), " ", vtos(v_up), "\n");
};

void(string name, float skel) bones =
{
	print(name, " ", ftos(skel_get_numbones(skel)), "\n");
	for (float i = 1; i <= skel_get_numbones(skel); i++)
		told(ftos(i), skel_get_bonerel(skel, i));
};

void() building =
{
	print("== building\n");
	// spec FTEBI-44.1
	float skel = skel_create(moving);
	bones("new", skel);
	print("absolute ", ftos(skel_get_numbones(skel_create(moving, 1))), "\n");
	shower.frame = 0;
	shower.frame1time = 0.15;
	// spec FTEBI-44.3
	print("built ", ftos(skel_build(skel, shower, moving, 0, 0, 0) == skel), "\n");
	bones("walk", skel);
	shower.frame = 1;
	skel_build(skel, shower, moving, 0.25, 0, 0);
	bones("three parts wave", skel);
	skel_build(skel, shower, moving, 0.5, 2, 2, 0.75);
	bones("the arm alone", skel);
	skel_build(skel, shower, moving, 0, 2, 0, 0);
	bones("cleared from the arm on", skel);
	skel_build(skel, shower, moving, 0, 3, 1);
	bones("no bones", skel);
	skel_build(skel, shower, moving, 0, -2, 90);
	bones("too many bones", skel);
	print("no model ", ftos(skel_build(skel, shower, 200, 0, 0, 0)), "\n");
	print("no skeleton ", ftos(skel_build(77, shower, moving, 0, 0, 0)), "\n");
	print("a map ", ftos(skel_build(skel, shower, 1, 0, 0, 0) == skel), "\n");
	bones("from a map", skel);
	// spec FTEBI-44.4
	shower.baseframe = 1;
	shower.basebone = 2;
	shower.frame = 0;
	skel_build(skel, shower, moving, 0, 0, 0);
	// FTE gives the other half the pose of the first.
	told("base 1", skel_get_bonerel(skel, 1));
	told("base 2", skel_get_bonerel(skel, 2));
	shower.basebone = 0;
	// A skeleton that skel_build makes has no model.
	float made = skel_build(0, shower, moving, 0, 0, 0);
	bones("made", made);
	print("made of ", skel_get_bonename(made, 1), " ", ftos(skel_get_boneparent(made, 2)), "\n");
	float whole = skel_create(moving, 1);
	print("part of an absolute one ", ftos(skel_build(whole, shower, moving, 0, 1, 2)), "\n");
	print("all of it ", ftos(skel_build(whole, shower, moving, 0, 0, 0) == whole), "\n");
	bones("once absolute", whole);
};

void() pointers =
{
	skelblend_t part[2];
	print("== by pointer\n");
	// spec FTEBI-44.5
	float skel = skel_create(moving);
	part[0].firstbone = part[0].lastbone = 0i;
	part[0].scale[0] = 0.75;
	part[0].scale[1] = 0.25;
	part[0].animation[1] = 1i;
	part[0].animationtime[0] = 0.12;
	part[0].animationtime[1] = 0.05;
	part[1].firstbone = 2i;
	part[1].lastbone = 3i;
	part[1].prescale = 0.5;
	part[1].scale[0] = 0.5;
	part[1].animation[0] = 1i;
	print("one ", ftos(skel_build_ptr(skel, 1i, &part[0], sizeof(skelblend_t)) == skel), "\n");
	bones("one", skel);
	print("two ", ftos(skel_build_ptr(skel, 2i, &part[0], sizeof(skelblend_t)) == skel), "\n");
	bones("two", skel);
	print("none ", ftos(skel_build_ptr(skel, 0i, &part[0], sizeof(skelblend_t)) == skel), "\n");
	print("small ", ftos(skel_build_ptr(skel, 1i, &part[0], 8i)), "\n");
	print("no skeleton ", ftos(skel_build_ptr(0, 1i, &part[0], sizeof(skelblend_t))), "\n");
	part[1].scale[0] = 0;
	skel_build_ptr(skel, 1i, &part[1], sizeof(skelblend_t));
	bones("halved", skel);
	part[1].prescale = 1;
	skel_build_ptr(skel, 1i, &part[1], sizeof(skelblend_t));
	bones("kept", skel);
	part[1].prescale = 0;
	skel_build_ptr(skel, 1i, &part[1], sizeof(skelblend_t));
	bones("cleared", skel);
	part[0].sourcemodelindex = aiming;
	part[0].subblend[0] = 0.5;
	part[0].subblend[1] = -0.25;
	part[0].controllers[0] = 20;
	part[0].scale[1] = 0;
	for (int i = 0i; i < 4i; i += 1i)
	{
		part[0].animation[0] = i;
		skel_build_ptr(skel, 1i, &part[0], sizeof(skelblend_t));
		bones(strcat("life ", itos(i)), skel);
	}
};

void() turning =
{
	print("== turning\n");
	float skel = skel_create(moving);
	shower.frame = 0;
	skel_build(skel, shower, moving, 0, 0, 0);
	// spec FTEBI-44.6
	for (float i = -1; i <= 4; i++)
		told(strcat("absolute ", ftos(i)), skel_get_boneabs(skel, i));
	told("relative 0", skel_get_bonerel(skel, 0));
	makevectors('10 20 30');
	// spec FTEBI-44.7
	skel_set_bone(skel, 2, '1 2 3');
	bones("set", skel);
	skel_set_bone(skel, 3, '4 5 6', '0 1 0', '1 0 0', '0 0 1');
	skel_premul_bone(skel, 1, '1 0 0', '0 1 0', '1 0 0', '0 0 1');
	bones("turned before", skel);
	skel_postmul_bone(skel, 1, '1 0 0', '0 1 0', '1 0 0', '0 0 1');
	bones("turned after", skel);
	skel_premul_bones(skel, 2, 3, '0 0 9', '1 0 0', '0 -1 0', '0 0 1');
	bones("raised", skel);
	makevectors('0 90 0');
	skel_premul_bones(skel, 1, 9, '0 0 0');
	bones("all turned", skel);
	skel_set_bone(skel, 9, '1 2 3');
	skel_set_bone(99, 1, '1 2 3');
	skel_premul_bone(skel, 0, '1 2 3');
	bones("no such bone", skel);

	print("== copying\n");
	// spec FTEBI-44.8
	float other = skel_create(moving);
	skel_copybones(other, skel, 0, 0);
	bones("copied", other);
	skel_set_bone(skel, 2, '7 7 7');
	skel_copybones(other, skel, 2, 2);
	bones("one copied", other);
	float whole = skel_create(moving, 1);
	skel_copybones(whole, skel, 0, 0);
	// FTE reads what is before the first bone for the parent of the root.
	told("2", skel_get_bonerel(whole, 2));
	told("3", skel_get_bonerel(whole, 3));
	for (float b = 1; b <= 3; b++)
		told(strcat("absolute ", ftos(b)), skel_get_boneabs(whole, b));
	skel_copybones(skel, whole, 0, 0);
	bones("back", skel);
	skel_copybones(skel, 99, 0, 0);

	print("== memory\n");
	// spec FTEBI-44.12
	float *numbers = skel_mmap(skel);
	numbers[3] = 100;
	numbers[15] += 5;
	bones("written", skel);
	print("none ", itos((int)skel_mmap(99)), "\n");
	print("ragdoll ", ftos(skel_ragupdate(shower, "", 0)), "\n");
};

void() names =
{
	print("== names\n");
	float skel = skel_create(moving);
	// spec FTEBI-44.13
	print(skel_get_bonename(skel, 0), "|", skel_get_bonename(skel, 3), "|");
	print(skel_get_bonename(skel, 4), "|", skel_get_bonename(99, 1), "\n");
	print(ftos(skel_get_boneparent(skel, 0)), " ", ftos(skel_get_boneparent(skel, 3)), " ");
	print(ftos(skel_get_boneparent(skel, 4)), " ", ftos(skel_get_boneparent(99, 1)), "\n");
	print(ftos(skel_find_bone(skel, "arm")), " ", ftos(skel_find_bone(skel, "ARM")), " ");
	print(ftos(skel_find_bone(skel, "")), " ", ftos(skel_find_bone(99, "arm")), "\n");
	print(ftos(skel_get_numbones(99)), "\n");
};

void() in_map =
{
	print("== in the map\n");
	entity e = spawn();
	setmodel(e, "models/bones.iqm");
	setorigin(e, '100 200 50');
	e.angles = '20 30 40';
	// spec FTEBI-44.9
	float skel = skel_create(moving);
	skel_build(skel, e, moving, 0, 0, 0);
	told("no skeleton", gettaginfo(e, 3));
	told("tag 0", gettaginfo(e, 0));
	told("tag 9", gettaginfo(e, 9));
	e.skeletonindex = skel;
	skel_set_bone(skel, 1, '0 0 20', '1 0 0', '0 -1 0', '0 0 1');
	told("its own", gettaginfo(e, 3));
	// spec FTEBI-44.10
	skel_set_bone_world(e, 2, '110 210 60', '10 80 0');
	bones("by angles", skel);
	told("by angles", gettaginfo(e, 2));
	skel_set_bone_world(e, 3, '120 210 60', '0 1 0', '1 0 0', '0 0 1');
	bones("by directions", skel);
	told("by directions", gettaginfo(e, 3));
	makevectors('0 45 0');
	skel_set_bone_world(e, 1, '100 200 60');
	bones("by the globals", skel);
	skel_set_bone_world(e, 7, '100 200 60');
	skel_set_bone_world(shower, 1, '100 200 60');
	bones("no bone or skeleton", skel);

	entity rider = spawn();
	setmodel(rider, "models/life.mdl");
	setorigin(rider, '1 2 3');
	rider.angles = '5 6 7';
	told("a Half-Life model", gettaginfo(rider, 0));
	// spec FTEBI-44.11
	setattachment(rider, e, "hand");
	print("held at ", ftos(rider.tag_index), " ", ftos(rider.tag_entity == e), "\n");
	told("held", gettaginfo(rider, 0));
	told("held, bone 2", gettaginfo(rider, 2));
	entity third = spawn();
	setattachment(third, rider, "arm");
	print("held at ", ftos(third.tag_index), "\n");
	told("third", gettaginfo(third, 0));
	// What FTE prints here names the entities by number, and its dedicated server has more slots.
	cvar_set("developer", "0");
	setattachment(rider, e, "nosuch");
	cvar_set("developer", "1");
	print("no tag ", ftos(rider.tag_index), "\n");
	told("no tag", gettaginfo(rider, 0));
	setattachment(rider, world, "hand");
	print("let go ", ftos(rider.tag_index), " ", ftos(rider.tag_entity == world), "\n");
	setattachment(third, third, "");
	told("held by itself", gettaginfo(third, 0));

	print(ftos(gettagindex(e, "hand")), " ", ftos(gettagindex(e, "")), " ");
	print(ftos(gettagindex(third, "hand")), " ", ftos(gettagindex(rider, "muzzle")), "\n");
	skel_delete(skel);
	print("deleted ", ftos(skel_get_numbones(skel)), "\n");
	skel_delete(99);
};

void() test =
{
	precache_model("models/bones.iqm");
	precache_model("models/life.mdl");
	moving = getmodelindex("models/bones.iqm");
	aiming = getmodelindex("models/life.mdl");
	shower = spawn();
	setmodel(shower, "models/bones.iqm");
	building();
	pointers();
	turning();
	names();
	in_map();
};
