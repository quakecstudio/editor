// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that keep texts and values: string buffers and hash tables.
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

void() buffers =
{
	local float a, b, c;
	print("buffers\n");
	// spec FTEBI-6.1: handles from 1, a deleted one's given out again
	a = buf_create(); b = buf_create("string", 0); c = buf_create("number");
	line(a); line(b); line(c);
	buf_del(a); a = buf_create("STRING"); line(a);
	// spec FTEBI-6.2: a text goes to the first empty place, or the end
	line(bufstr_add(a, "pear", 1)); line(bufstr_add(a, "apple", 1));
	bufstr_set(a, 5, "fig"); all(a);
	line(bufstr_add(a, "plum", 0)); line(bufstr_add(a, "last", 1)); all(a);
	bufstr_free(a, 1); bufstr_free(a, 90); all(a);
	bufstr_set(a, 2000000, "too far"); all(a);
	quoted(bufstr_get(a, 1.9)); quoted(bufstr_get(77, 0));
	// spec FTEBI-6.3: joined without the empty places
	quoted(buf_implode(a, ", "));
	bufstr_set(b, 0, ""); bufstr_set(b, 1, "x"); bufstr_set(b, 2, ""); bufstr_set(b, 3, "y");
	quoted(buf_implode(b, "-"));
	// spec FTEBI-6.4: sorting takes the empty places out
	bufstr_set(a, 1, "Zebra");
	buf_copy(a, b); buf_sort(b, 0, 0); all(b); buf_sort(b, 0, 1); all(b);
	buf_copy(a, a); all(a);
	buf_copy(99, a); all(a);
	// spec FTEBI-6.5: how a text is found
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
	// spec FTEBI-6.6: the names of settings, sorted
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
	// spec FTEBI-7.1
	t = hash_createtab(8); u = hash_createtab(2, 1); line(t); line(u);
	hash_add(t, "origin", '1 2 3'); shown(hash_get(t, "origin"));
	shown(hash_get(t, "none")); shown(hash_get(t, "none", '7 8 9'));
	// spec FTEBI-7.2: names keep their case, and a new value takes the place of the old
	hash_add(t, "origin", '4 5 6'); shown(hash_get(t, "origin")); shown(hash_get(t, "Origin"));
	hash_add(u, "name", "text"); quoted(hash_get(u, "name"));
	hash_add(t, "", '1 1 1'); shown(hash_get(t, ""));
	// spec FTEBI-7.3: more than one value for a name, the newest first
	hash_add(t, "many", 1, 2 + 512); hash_add(t, "many", 2, 2 + 512); hash_add(t, "many", "three", 1 + 512);
	line(hash_get(t, "many", 0, 2)); line(hash_get(t, "many", 0, 2, 1)); line(hash_get(t, "many", 9, 2, 2));
	quoted(hash_get(t, "many")); quoted(hash_get(t, "many", "", 1));
	hash_add(t, "many", 5, 2 + 256); line(hash_get(t, "many", 0, 2)); line(hash_get(t, "many", 0, 2, 1));
	// spec FTEBI-7.4: what is deleted is given
	line(hash_delete(t, "many")); line(hash_delete(t, "many")); line(hash_delete(t, "many")); line(hash_delete(t, "many"));
	// spec FTEBI-7.5: names in the order of the table's lists
	hash_add(t, "alpha", '1 0 0'); hash_add(t, "beta", '1 0 0'); hash_add(t, "gamma", '1 0 0'); hash_add(t, "b\xe9", '1 0 0');
	print_codes(hash_getkey(t, 0)); print_codes(hash_getkey(t, 1)); print_codes(hash_getkey(t, 2)); print_codes(hash_getkey(t, 3));
	quoted(hash_getkey(t, 4)); quoted(hash_getkey(t, 5)); quoted(hash_getkey(t, -1));
	// spec FTEBI-7.6: table 0 is always there, for texts
	hash_add(0, "kept", "for the next map"); quoted(hash_get(0, "kept"));
	hash_destroytab(u); line(hash_createtab(4));
	cvar_set("developer", "1");
	hash_destroytab(44); hash_add(44, "a", '1 1 1'); shown(hash_get(44, "a", '3 2 1'));
	cvar_set("developer", "0");
};

void() test =
{
	buffers();
	listing();
	tables();
	hash_getkey(44, 0);
};
