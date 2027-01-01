// SPDX-License-Identifier: GPL-3.0-or-later
// The lists of sounds and models, an entity's model and size, and the light styles.

// Each builtin is found by its name (FTEBI-1.4).
void(string name, string value) cvar_set = #0;
string(float) ftos = #0;
vector(vector org) getlight = #0;
string(float style, optional __out vector rgb) getlightstyle = #0;
vector(float style) getlightstylergb = #0;
float(string modelname, optional float queryonly) getmodelindex = #0;
float(string soundname, optional float queryonly) getsoundindex = #0;
void(float style, string value, ...) lightstyle = #0;
void(float style, float value) lightstylestatic = #0;
float(float style) lightstylevalue = #0;
string(float mdlindex) modelnameforindex = #0;
float(string effectname) particleeffectnum = #0;
string(string s) precache_file = #0;
string(string s) precache_model = #0;
string(string s) precache_sound = #0;
float(string mname) precache_vwep_model = #0;
void(string text, ...) print = #0;
void(entity e, string m) setmodel = #0;
void(entity e, vector o) setorigin = #0;
void(entity e, vector min, vector max) setsize = #0;
string(float sndindex) soundnameforindex = #0;
entity() spawn = #0;
string(vector) vtos = #0;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) text = { print("[", s, "]\n"); };
void(entity e) box = { print(vtos(e.mins), " ", vtos(e.maxs), " ", vtos(e.size), "\n"); };

void() lists =
{
	// spec FTEBI-30.2, FTEBI-30.3: a name that is added late, and one that is there
	float a = getmodelindex("progs/one.mdl");
	text(precache_model("progs/two.mdl"));
	line(getmodelindex("progs/two.mdl") - a);
	line(getmodelindex("progs/one.mdl") - a);
	float s = getsoundindex("misc/one.wav");
	text(precache_sound("misc/two.wav"));
	line(getsoundindex("misc/two.wav") - s);
	text(precache_file("anything"));
	cvar_set("dpcompat_precachesoundhack", "0");
	// spec FTEBI-30.4: a question alone
	line(getmodelindex("progs/none.mdl", 1));
	line(getsoundindex("misc/none.wav", 1));
	line(getmodelindex("progs/one.mdl", 1) - a);
	// spec FTEBI-30.5: the name of a number
	text(modelnameforindex(a));
	text(modelnameforindex(1));
	text(modelnameforindex(0));
	text(modelnameforindex(-1));
	text(modelnameforindex(4000));
	text(soundnameforindex(s + 1));
	text(soundnameforindex(0));
	text(soundnameforindex(5000));
	// spec FTEBI-30.3: no name
	text(precache_model(""));
	line(getmodelindex(""));
	line(getsoundindex(""));
	// spec FTEBI-30.7: the numbers of effects
	line(particleeffectnum("mod.smoke"));
	line(particleeffectnum("mod.fire"));
	line(particleeffectnum("mod.smoke"));
	line(particleeffectnum(""));
	// spec FTEBI-30.1, FTEBI-30.6: the first frame is a part of the level's start
	precache_vwep_model("progs/w.mdl");
	precache_vwep_model("progs/x.mdl");
	line(precache_vwep_model("progs/w.mdl"));
	line(precache_vwep_model("progs/x.mdl"));
	line(precache_vwep_model("progs/\"w.mdl"));
};

void() models =
{
	entity e = spawn();
	// spec FTEBI-31.4: a model that is known, one that is not, and none
	setmodel(e, "progs/one.mdl");
	text(e.model); line(e.modelindex - getmodelindex("progs/one.mdl")); box(e);
	setmodel(e, "progs/new.mdl");
	text(e.model); line(e.modelindex - getmodelindex("progs/new.mdl"));
	// spec FTEBI-31.3: a size that the program gives
	setsize(e, '-1 -2 -3', '4 5 6'); box(e); print(vtos(e.absmin), "\n");
	setorigin(e, '10 20 30'); print(vtos(e.absmin), vtos(e.absmax), "\n");
	setmodel(e, "");
	text(e.model); line(e.modelindex); box(e);
	setsize(e, '4 4 4', '-4 -4 -4'); box(e);
};

void() styles =
{
	string s; vector c;
	// spec FTEBI-32.3: a style's text and colour
	lightstyle(40, "abc");
	s = getlightstyle(40, c); print(s, vtos(c), "\n");
	lightstyle(40, "m", '1 0.5 0');
	s = getlightstyle(40, c); print(s, vtos(c), "\n");
	s = getlightstyle(41, c); print("[", s, "]", vtos(c), "\n");
	s = getlightstyle(-1, c); print("[", s, "]", vtos(c), "\n");
	// spec FTEBI-32.5: how bright its first letter is
	line(lightstylevalue(40));
	line(lightstylevalue(41));
	lightstyle(40, "z"); line(lightstylevalue(40));
	// spec FTEBI-32.4: what the light is now
	print(vtos(getlightstylergb(40)), "\n");
	lightstyle(40, "m", '1 0.5 0'); print(vtos(getlightstylergb(40)), "\n");
	lightstyle(40, "=0.5"); print(vtos(getlightstylergb(40)), "\n");
	// Past the end of its list FTE reads what is in the memory there.
	print(vtos(getlightstylergb(39)), "\n");
	// spec FTEBI-32.6: a number for a letter
	lightstylestatic(42, 12); print(getlightstyle(42), "\n");
	lightstylestatic(42, 99); print(getlightstyle(42), "\n");
	lightstylestatic(42, -3); print(getlightstyle(42), "\n");
	// spec FTEBI-32.1: a style that is too long, and one past the last
	lightstyle(43, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
	print(getlightstyle(43), "\n");
	lightstyle(300, "b"); print(getlightstyle(300), "\n");
	lightstyle(-1, "b");
	lightstyle(70000, "b");
	// spec FTEBI-32.7: a server without lights
	print(vtos(getlight('0 0 40')), "\n");
};

void() test =
{
	lists();
	models();
	styles();
};
