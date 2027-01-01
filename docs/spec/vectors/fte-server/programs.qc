// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that reach the program's functions and globals by name (FTEBI-19).
// Each builtin is found by its name (FTEBI-1.4).
void(.../*, string funcname*/) callfunction = #0;
void(string name, string value) cvar_set = #0;
__variant(float prnum, string funcname, ...) externcall = #0;
__variant(float prnum, void() func, ...) externrefcall = #0;
void(float prnum, __variant newval, string varname, ...) externset = #0;
__variant(float prnum, string varname, ...) externvalue = #0;
string(float) ftos = #0;
float(string s) isfunction = #0;
void() coredump = #0;
void(float fhandle) fclose = #0;
string(float fhandle) fgets = #0;
float(string filename, float mode) fopen = #0;
float(string s1, string s2, optional float len) strncmp = #0;
void(string text,...) print = #0;
void(string name, float evaltype, void *ptr) setwatchpoint = #0;
string(vector) vtos = #0;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };

float g_float = 1.5; vector g_vector = '1 2 3'; string g_string = "text"; int g_int = 7i;
float g_watched; int g_watched_int;

float(float a, float b) sum = { print("sum\n"); return a + b; };
vector(vector a, string b, float c, vector d, float e, float f) many =
{
	print(vtos(a), " ", b, " ", ftos(c), "\n");
	print(vtos(d), " ", ftos(e), " ", ftos(f), "\n");
	return d;
};
void(string name, float a, float b, float c, float d, float e) MissingFunc =
{
	print("missing ", name, "\n");
	print(ftos(a), " ", ftos(b), " ", ftos(c), "\n", ftos(d), " ");
	line(e);
};

void() changed = { print("changed\n"); };
void() other_one = { print("other\n"); };

void() externs =
{
	local float n;
	local vector v;
	local string s;
	local float *at;
	print("externs\n");
	// FTEBI-19.4
	n = externcall(0, "sum", 2, 3); line(n);
	n = externcall(-1, "sum", 4, 5); line(n);
	n = externcall(-2, "0:sum", 4, 6); line(n);
	n = externcall(-3, "sum", 4, 7); line(n);
	v = externcall(0, "many", '1 2 3', "b", 4, '5 6 7', 8, 9); print(vtos(v), "\n");
	externcall(0, "nothing", 1, 2, 3, 4, 5);
	externcall(0, "1:sum", 1, 2, 3, 4, 5);
	externcall(0, "x:sum", 1, 2);
	n = externrefcall(0, sum, 7, 8); line(n);
	// FTEBI-19.2, FTEBI-19.3
	n = externvalue(0, "g_float"); line(n);
	n = externvalue(-2, "g_", "float"); line(n);
	v = externvalue(0, "g_vector"); print(vtos(v), "\n");
	s = externvalue(0, "g_string"); quoted(s);
	n = externvalue(0, "g_nothing"); line(n);
	n = externvalue(1, "g_float"); line(n);
	n = externvalue(-3, "g_float"); line(n);
	at = externvalue(0, "&g_float"); line(at == &g_float); *at = 4; line(g_float);
	at = externvalue(0, "&g_nothing"); line(at == __NULL__);
	void(float n) called = externvalue(0, "line"); line(called == line);
	externset(0, 9, "g_float"); line(g_float);
	externset(0, '4 5 6', "g_vector"); print(vtos(g_vector), "\n");
	externset(0, "new", "g_", "string"); quoted(g_string);
	externset(0, 12i, "g_int"); line(g_int);
	externset(1, 3, "g_float"); externset(-1, 10, "g_float"); line(g_float);
	externset(0, 3, "g_nothing");
	externset(0, '7 8 9', "g_vector_y"); print(vtos(g_vector), "\n");
	// FTEBI-19.1
	line(isfunction("0:sum")); line(isfunction("1:sum")); line(isfunction("65:sum"));
	line(isfunction(":sum")); line(isfunction("sum:"));
	callfunction(3, 4, "0:sum");
	// FTEBI-14.3: the function that the global holds now
	callfunction("changed"); externset(0, other_one, "changed"); callfunction("changed"); line(isfunction("changed"));
	// FTEBI-19.1: a global that holds no function counts as none
	externset(0, __NULL__, "changed"); line(isfunction("changed")); callfunction("changed");
	externcall(0, "changed", 1, 2, 3, 4, 5); line(externvalue(0, "changed") == __NULL__);
};

void() watches =
{
	print("watches\n");
	// FTEBI-19.5, FTEVM-22.1, FTEVM-22.2
	setwatchpoint("the float", 2, &g_watched);
	g_watched = 3; g_watched = 3; g_watched = -4.25;
	setwatchpoint("the number", 8, &g_watched_int);
	g_watched = 5; g_watched_int = 70000i;
	setwatchpoint("a null", 2, (float*)0x7ffffff0i);
	setwatchpoint("low", 8, (float*)-4i);
	g_watched_int = 5i;
};

var void() s_none; var void() s_held = changed; var void() s_gone = changed; var void() s_own = { print("own\n"); }; var void() s_wrong;
var int s_zero; var float s_five = 5; var vector s_way = '1 2 3'; nosave float s_lost = 4;

void() saved =
{
	local float f;
	local string s;
	print("saved\n");
	// FTEBI-16.8: the globals that a saved game keeps
	*(int *)&s_wrong = 0x01000002i;
	s_gone = __NULL__;
	coredump();
	f = fopen("core.txt", 0); line(f >= 0);
	if (f < 0) return;
	while ((s = fgets(f))) if (!strncmp(s, "\"s_", 3)) print(s, "\n");
	fclose(f);
};

void() test =
{
	cvar_set("developer", "0");
	externs(); watches(); saved();
	cvar_set("developer", "1");
};
