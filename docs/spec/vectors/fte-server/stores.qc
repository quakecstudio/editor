// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that keep texts and values: string buffers and hash tables (FTEBI-6, FTEBI-7).
// Each builtin is found by its name (FTEBI-1.4).
void(float bufhandle_from, float bufhandle_to) buf_copy = #0;
float() buf_create = #0;
void(float strbuf, string pattern, string antipattern) buf_cvarlist = #0;
void(float bufhandle) buf_del = #0;
float(float bufhandle) buf_getsize = #0;
string(float bufhandle, string glue) buf_implode = #0;
void(float bufhandle, float sortprefixlen, float backward) buf_sort = #0;
float(float bufhandle, string str, float ordered) bufstr_add = #0;
float(float bufhandle, string match, float matchrule, float startpos, float step) bufstr_find = #0;
void(float bufhandle, float string_index) bufstr_free = #0;
string(float bufhandle, float string_index) bufstr_get = #0;
void(float bufhandle, float string_index, string str) bufstr_set = #0;
void(string name, string value) cvar_set = #0;
string(float) ftos = #0;
void(float table, string name, __variant value, optional float typeandflags) hash_add = #0;
float(float tabsize, optional float defaulttype) hash_createtab = #0;
__variant(float table, string name) hash_delete = #0;
void(float table) hash_destroytab = #0;
__variant(float table, string name, optional __variant deflt, optional float requiretype, optional float index) hash_get = #0;
void(float table, void(string keyname, __variant val) callback, optional string name) hash_getcb = #0;
string(float table, float idx) hash_getkey = #0;
void(string text,...) print = #0;
float(string name, string value, optional float flags) registercvar = #0;
float(string str, float index) str2chr = #0;
float(string) strlen = #0;
string(vector) vtos = #0;

void(string s) print_codes =
{
	local float i;
	for (i = 0; i < strlen(s); i++)
		print(ftos(str2chr(s, i)), " ");
	print("\n");
};
void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };
void(vector v) shown = { print(vtos(v), "\n"); };

void(float buf) all =
{
	local float i, n;
	n = buf_getsize(buf);
	for (i = 0; i < n; i++)
		print("[", bufstr_get(buf, i), "] ");
	print(ftos(n), "\n");
};

void(string keyname, __variant val) seen = { print("seen\n"); };

void(float table) keys =
{
	local float i;
	hash_add(table, "alpha", '1 0 0'); hash_add(table, "beta", '1 0 0'); hash_add(table, "gamma", '1 0 0'); hash_add(table, "delta", '1 0 0');
	for (i = 0; i < 4; i++)
		print(hash_getkey(table, i), " ");
	print("\n");
};

void() buffers =
{
	local float a, b, c;
	print("buffers\n");
	// FTEBI-6.1: handles from 1, a deleted one's given out again
	a = buf_create(); b = buf_create("string", 0); c = buf_create("number");
	line(a); line(b); line(c);
	buf_del(a); a = buf_create("STRING"); line(a);
	// FTEBI-6.2: a text goes to the first empty place, or the end
	line(bufstr_add(a, "pear", 1)); line(bufstr_add(a, "apple", 1));
	bufstr_set(a, 5, "fig"); all(a);
	line(bufstr_add(a, "plum", 0)); line(bufstr_add(a, "last", 1)); all(a);
	bufstr_free(a, 1); bufstr_free(a, 90); all(a);
	bufstr_set(a, 2000000, "too far"); all(a);
	quoted(bufstr_get(a, 1.9)); quoted(bufstr_get(77, 0));
	// FTEBI-6.3: joined without the empty places
	quoted(buf_implode(a, ", "));
	bufstr_set(b, 0, ""); bufstr_set(b, 1, "x"); bufstr_set(b, 2, ""); bufstr_set(b, 3, "y");
	quoted(buf_implode(b, "-"));
	// FTEBI-6.4: sorting takes the empty places out
	bufstr_set(a, 1, "Zebra");
	buf_copy(a, b); buf_sort(b, 0, 0); all(b); buf_sort(b, 0, 1); all(b);
	buf_copy(a, a); all(a);
	buf_copy(99, a); all(a);
	// FTEBI-6.5: how a text is found
	line(bufstr_find(b, "fig", 1, 0, 1)); line(bufstr_find(b, "p", 2, 0, 1)); line(bufstr_find(b, "p", 2, 3, 1));
	line(bufstr_find(b, "m", 3, 0, 1)); line(bufstr_find(b, "ea", 4, 0, 1)); line(bufstr_find(b, "*A*", 0, 0, 1));
	line(bufstr_find(b, "?ig", 5, 0, 1)); line(bufstr_find(b, "FIG", 0, 0, 1)); line(bufstr_find(b, "none", 1, 0, 1));
	line(bufstr_find(b, "p", 2, 0, 2)); line(bufstr_find(b, "p", 2, -1, 1)); line(bufstr_find(b, "p", 2, 0, 0));
	bufstr_set(b, 0, "dir/file"); line(bufstr_find(b, "dir*file", 5, 0, 1)); line(bufstr_find(b, "dir*/file", 5, 0, 1));
	line(bufstr_find(b, "", 4, 0, 1));
};

void() listing =
{
	local float a;
	print("listing\n");
	// FTEBI-6.6: the names of settings, sorted
	registercvar("zz_two", "2", 0); registercvar("zz_one", "1", 0); registercvar("zz_not", "1", 0);
	a = buf_create();
	buf_cvarlist(a, "zz_", ""); all(a);
	buf_cvarlist(a, "zz_", "zz_n"); all(a);
	buf_cvarlist(a, "z?_*o*", "*not"); all(a);
};

void() tables =
{
	local float t, u;
	print("tables\n");
	// FTEBI-7.1
	t = hash_createtab(8); u = hash_createtab(2, 1); line(t); line(u);
	hash_add(t, "origin", '1 2 3'); shown(hash_get(t, "origin"));
	shown(hash_get(t, "none")); shown(hash_get(t, "none", '7 8 9'));
	// FTEBI-7.2: names keep their case, and a new value takes the place of the old
	hash_add(t, "origin", '4 5 6'); shown(hash_get(t, "origin")); shown(hash_get(t, "Origin"));
	hash_add(u, "name", "text"); quoted(hash_get(u, "name"));
	hash_add(t, "", '1 1 1'); shown(hash_get(t, ""));
	// FTEBI-7.3: more than one value for a name, the newest first
	hash_add(t, "many", 1, 2 + 512); hash_add(t, "many", 2, 2 + 512); hash_add(t, "many", "three", 1 + 512);
	line(hash_get(t, "many", 0, 2)); line(hash_get(t, "many", 0, 2, 1)); line(hash_get(t, "many", 9, 2, 2));
	quoted(hash_get(t, "many")); quoted(hash_get(t, "many", "", 1));
	hash_add(t, "many", 5, 2 + 256); line(hash_get(t, "many", 0, 2)); line(hash_get(t, "many", 0, 2, 1));
	// FTEBI-7.4: what is deleted is given
	line(hash_delete(t, "many")); line(hash_delete(t, "many")); line(hash_delete(t, "many")); line(hash_delete(t, "many"));
	// FTEBI-7.5: names in the order of the table's lists
	hash_add(t, "alpha", '1 0 0'); hash_add(t, "beta", '1 0 0'); hash_add(t, "gamma", '1 0 0'); hash_add(t, "b\xe9", '1 0 0');
	print_codes(hash_getkey(t, 0)); print_codes(hash_getkey(t, 1)); print_codes(hash_getkey(t, 2)); print_codes(hash_getkey(t, 3));
	quoted(hash_getkey(t, 4)); quoted(hash_getkey(t, 5)); quoted(hash_getkey(t, -1));
	// FTEBI-7.6: table 0 is always there, for texts
	hash_add(0, "kept", "for the next map"); quoted(hash_get(0, "kept"));
	hash_destroytab(u); line(hash_createtab(4));
	// it calls nothing
	hash_getcb(t, seen, "alpha");
	// FTEBI-7.5: a table of fewer than 4 lists has 64
	keys(hash_createtab(2)); keys(hash_createtab(4));
	cvar_set("developer", "1");
	hash_destroytab(44); hash_add(44, "a", '1 1 1'); shown(hash_get(44, "a", '3 2 1'));
	cvar_set("developer", "0");
};

void() test =
{
	cvar_set("developer", "0");
	buffers();
	listing();
	tables();
	hash_getkey(44, 0);
};
