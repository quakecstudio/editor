// SPDX-License-Identifier: GPL-3.0-or-later
// A program that the first one adds (FTEVM-24, FTEBI-52).
// Each builtin is found by its name (FTEBI-1.4).
// FTE shares a global by its slot, so both programs declare it first (spec FTEVM-24.6).
shared float in_common;
float(string progsname) addprogs = #0;
void(.../*, string funcname*/) callfunction = #0;
void(string name, string value) cvar_set = #0;
string(string name) cvar_string = #0;
__variant(float prnum, string funcname, ...) externcall = #0;
void(float prnum, __variant newval, string varname, ...) externset = #0;
__variant(float prnum, string varname, ...) externvalue = #0;
string(float) ftos = #0;
float(string s) isfunction = #0;
void(string text,...) print = #0;
void(entity) remove = #0;
entity() spawn = #0;
string(string fmt, ...) sprintf = #0;
float(string) strlen = #0;

// A program that the first one adds with `addprogs`, `added/addon.qc`, and what they share.
//
// `externcall` only runs functions here that call nothing when they are the added program's:
// FTE goes on in the wrong program after the others (spec FTEBI-19.6).

var float total = 100;
var float only_first = 21;
var float autocvar_t_first = 5;
var string autocvar_t_text = "none";
var vector autocvar_t_way = '1 2 3';

void(string text, float number) of_the_first = {
	print(sprintf("the first is told %s %g, with %g\n", text, number, total));
};

void() own = {
	print(sprintf("own %g %s\n", total, self.netname));
};

void() test = {
	print(sprintf("none %g\n", addprogs("")));
	print(sprintf("missing %g\n", addprogs("missing.dat")));
	in_common = 40;
	self = spawn();
	self.netname = "the self";
	float program = addprogs("addon.dat");
	print(sprintf("number %g, again %g\n", program, addprogs("addon.dat")));

	float(float) add = externvalue(program, "add");
	print(sprintf("gives %g\n", add(4)));
	print(sprintf("gives %g\n", externcall(program, "add_quietly", 1)));
	print(sprintf("holds %g and %g\n", externvalue(program, "total"), total));
	externset(program, 50, "total");
	print(sprintf("gives %g\n", add(0)));

	vector(vector, float) scaled = externvalue(program, "scaled");
	print(sprintf("%v\n", scaled('1 2 3', 2)));
	string(string, string) joined = externvalue(program, "joined");
	print(joined("one", "two"), "\n");
	string title = externvalue(program, "title");
	print(title, " ", ftos(strlen(title)), "\n");

	void() call_back = externvalue(program, "call_back");
	call_back();
	print(sprintf("in common %g\n", in_common));

	entity e = spawn();
	void(entity) mark = externvalue(program, "mark");
	mark(e);
	print(sprintf("%s %g, self %s\n", e.netname, e.health, self.netname));
	remove(e);

	void() look = externvalue(program, "look");
	look();
	print(sprintf("any %g last %g\n", externvalue(-2, "only_here"), externvalue(-2, "total")));
	void(void()) run_it = externvalue(program, "run_it");
	run_it(own);
	print(sprintf("is function %g %g\n", isfunction("add"), isfunction("nothing")));
	callfunction(3, "add_quietly");
	print(sprintf("holds %g\n", externvalue(program, "total")));
	externcall(0, "own");
	externcall(-1, "own");
	print(sprintf("gives %g\n", externcall(-2, "add_quietly", 1)));
	print(sprintf("gives %g\n", externcall(0, "1:add_quietly", 1)));
	externcall(program, "0:own");

	print(sprintf("settings %g %s %v\n", autocvar_t_first, autocvar_t_text, autocvar_t_way));
	print(cvar_string("t_first"), " ", cvar_string("t_shown"), " ", cvar_string("t_way"), "\n");
	cvar_set("t_first", "8");
	cvar_set("t_text", "a new one");
	cvar_set("t_way", "4 5");
	cvar_set("t_shown", "0x10");
	print(sprintf("settings %g %s %v\n", autocvar_t_first, autocvar_t_text, autocvar_t_way));
	void() show_settings = externvalue(program, "show_settings");
	show_settings();
};
