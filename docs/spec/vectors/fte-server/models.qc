// SPDX-License-Identifier: GPL-3.0-or-later
// The animations, events and bones that FTE finds in the models of models/.
// Each builtin is found by its name (FTEBI-1.4).
void(string text,...) print = #0;
string(float) ftos = #0;
string(int) itos = #0;
float(string modelname, optional float queryonly) getmodelindex = #0;
float(float mdlidx) modelframecount = #0;
string(float modidx, float framenum) frametoname = #0;
float(float modidx, float framenum) frameduration = #0;
float(float modidx, string framename) frameforname = #0;
void(float modidx, float framenum, __inout float basetime, float targettime, void(float timestamp, int code, string data) callback) processmodelevents = #0;
string(float modidx, float skin) skintoname = #0;
float(float mdlindex, string skinname) skinforname = #0;
entity() spawn = #0;
void(entity ent, string mname) setmodel = #0;
float(float modlindex, optional float useabstransforms) skel_create = #0;
float(float skel) skel_get_numbones = #0;
string(float skel, float bonenum) skel_get_bonename = #0;
float(float skel, float bonenum) skel_get_boneparent = #0;
float(entity ent, string tagname) gettagindex = #0;
float(float skel, string tagname) skel_find_bone = #0;
vector(entity ent, float tagindex) gettaginfo = #0;
string(vector) vtos = #0;
void(float skel) skel_delete = #0;
void(entity) remove = #0;
void(string mname) precache_model = #0;
float(float modidx, float framenum, __inout float basetime, float targettime, __out int code, __out string data) getnextmodelevent = #0;
float(float modidx, float framenum, int eventidx, __out float timestamp, __out int code, __out string data) getmodeleventidx = #0;
float(float modidx, int actionid) frameforaction = #0;

.float frame1time;

void(float time, int code, string data) happened =
{
	print("   ", ftos(time), " ", itos(code), " ", data, "\n");
};

void(string name) animations =
{
	float number = getmodelindex(name);
	float count = modelframecount(number);
	print("  animations ", ftos(count), "\n");
	for (float i = 0; i < count; i++)
	{
		string title = frametoname(number, i);
		print("  ", ftos(i), " ", title, " lasts ", ftos(frameduration(number, i)));
		print(", found as ", ftos(frameforname(number, title)), "\n");
		// spec FTEBI-43.6
		float from = 0;
		processmodelevents(number, i, from, 0.7, happened);
		if (from != 0.7)
			print("   ended at ", ftos(from), "\n");
	}
	// spec FTEBI-43.1, FTEBI-43.2
	print("  none: ", ftos(frameduration(number, count)), " ", frametoname(number, count), " ");
	print(ftos(frameforname(number, "nosuch")), " ", ftos(frameforname(number, "")), "\n");
	// spec FTEBI-43.4
	print("  skins ", skintoname(number, 0), " ", ftos(skinforname(number, "red")), "\n");
};

void(string name) bones =
{
	entity e = spawn();
	setmodel(e, name);
	float skel = skel_create(e.modelindex, 1);
	if (!skel)
	{
		print("  no bones\n");
		return;
	}
	float count = skel_get_numbones(skel);
	print("  bones and tags ", ftos(count), "\n");
	for (float i = 1; i <= count; i++)
	{
		string title = skel_get_bonename(skel, i);
		print("  ", ftos(i), " ", title, " in ", ftos(skel_get_boneparent(skel, i)));
		print(" found as ", ftos(gettagindex(e, title)), " ", ftos(skel_find_bone(skel, title)), "\n");
	}
	// spec FTEBI-44.9
	for (float n = 0; n < modelframecount(e.modelindex); n++)
	{
		e.frame = n;
		e.frame1time = 0.15;
		print("  animation ", ftos(n), "\n");
		for (float b = 1; b <= count; b++)
		{
			vector place = gettaginfo(e, b);
			print("   ", vtos(place), " ", vtos(v_forward), " ", vtos(v_up), "\n");
		}
	}
	skel_delete(skel);
	remove(e);
};

void(string name) show =
{
	print("== ", name, "\n");
	precache_model(name);
	animations(name);
	bones(name);
};

void(float number, float animation, float from, float to) next =
{
	int code;
	string data;
	float time = from;
	float found = getnextmodelevent(number, animation, time, to, code, data);
	print("  from ", ftos(from), " to ", ftos(to), ": ", ftos(found), " ");
	print(ftos(time), " ", itos(code), " ", data, "\n");
};

void(float number, float animation, int event) numbered =
{
	float time;
	int code;
	string data;
	float found = getmodeleventidx(number, animation, event, time, code, data);
	print("  ", itos(event), ": ", ftos(found), " ", ftos(time), " ");
	print(itos(code), " ", data, "\n");
};

void() test =
{
	// spec FTEMDL-6.2, FTEMDL-6.3, FTEMDL-5.5
	show("models/quake.mdl");
	// spec FTEMDL-5.1, FTEMDL-5.4
	show("models/grouped.mdl");
	// spec FTEMDL-5.2
	show("models/json.iqm");
	// spec FTEMDL-2.1, FTEMDL-3.5, FTEMDL-3.6
	show("models/bones.iqm");
	show("models/solid.iqm");
	// spec FTEMDL-14.2, FTEMDL-14.3, FTEMDL-14.4, FTEMDL-14.6
	show("models/life.mdl");
	// spec FTEBI-43.5
	show("models/nosuch.mdl");

	print("== the next event\n");
	float iqm = getmodelindex("models/bones.iqm");
	// spec FTEBI-43.7
	next(iqm, 0, 0, 1);
	next(iqm, 0, 0.05, 1);
	next(iqm, 0, 0.1, 0.2);
	next(iqm, 0, 0.1, 0.36);
	next(iqm, 0, 10, 11);
	next(iqm, 1, 0, 0.25);
	next(iqm, 1, 0.25, 5);
	next(iqm, 9, 0, 5);
	next(9, 0, 0, 5);
	print("== events by number\n");
	// spec FTEBI-43.8
	numbered(iqm, 0, 0i);
	numbered(iqm, 0, 1i);
	numbered(iqm, 0, 2i);
	numbered(iqm, 0, -1i);
	numbered(iqm, 5, 0i);
	print("== actions\n");
	// spec FTEBI-43.3
	float life = getmodelindex("models/life.mdl");
	for (int action = 0i; action < 6i; action += 1i)
		print("  ", itos(action), " ", ftos(frameforaction(life, action)), "\n");
	print("  ", ftos(frameforaction(iqm, 0i)), " ", ftos(frameforaction(1, 0i)), "\n");
	print("== a map\n");
	print("  ", ftos(modelframecount(1)), " ", ftos(frameforname(1, "a")), "\n");
	print("  ", ftos(modelframecount(0)), " ", ftos(frameforname(0, "a")), "\n");
	print("  ", ftos(skel_create(1)), " ", ftos(skel_create(0)), " ", ftos(skel_create(-1)), "\n");
};
