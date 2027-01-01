// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that find, make, copy and remove entities, and that write them as text (FTEBI-15,
// FTEBI-16).
// Each builtin is found by its name (FTEBI-1.4).
string(float) argv = #0;
entity(entity from, optional entity to) copyentity = #0;
void(string name, string value) cvar_set = #0;
entity(float entnum) edict_num = #0;
string(float fieldnum) entityfieldname = #0;
typedef .__variant field_t;
field_t(float fieldnum) entityfieldref = #0;
float(float fieldnum) entityfieldtype = #0;
float(entity e, float nowreadonly) entityprotection = #0;
entity(entity start, .string field, string match) find = #0;
entity*(.__variant fld, __variant match, int type, __out int count) find_list = #0;
entity(.string field, string match, optional .entity chainfield) findchain = #0;
entity(.float field, float match, optional .entity chainfield) findchainflags = #0;
entity(.float field, float match, optional .entity chainfield) findchainfloat = #0;
float(string fieldname) findentityfield = #0;
entity(entity start, .float field, float match) findflags = #0;
entity(entity start, .__variant field, __variant match) findfloat = #0;
entity(vector org, float rad, optional .entity chainfield) findradius = #0;
entity*(vector org, float rad, __out int foundcount, int sort=0) findradius_list = #0;
string(float) ftos = #0;
string(entity e) generateentitydata = #0;
string(float fieldnum, entity ent) getentityfieldstring = #0;
string(int) itos = #0;
float(string s) loadfromdata = #0;
float(string s) loadfromfile = #0;
entity(entity) nextent = #0;
float(entity ent) num_for_edict = #0;
float(entity e, string s, optional float offset) parseentitydata = #0;
void(string text,...) print = #0;
float(float fieldnum, entity ent, string s) putentityfieldstring = #0;
void(entity) remove = #0;
void(entity e) removeinstant = #0;
entity(float entnum, optional __out float wasspawned) respawnedict = #0;
void(entity ent, vector neworg) setorigin = #0;
void(entity e, vector min, vector max) setsize = #0;
entity() spawn = #0;
float(string) strlen = #0;
string(string s, float start, float length) substring = #0;
float(string s, string separator1, ...) tokenizebyseparator = #0;
void(optional entity ent, optional vector neworigin) touchtriggers = #0;
string(vector) vtos = #0;
float(entity ent) wasfreed = #0;

.vector t_vector; .string t_name; .float t_float; .entity t_entity; .void() t_function;
.int t_int; .__double t_double; .entity t_link; .__uint64 t_wide; .float t_bits; .__uint t_uint;
.void() t_other; .__int64 t_long; .string t_second;

entity first;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };
// How far an entity is from the first of the test: the ones before differ between servers.
float(entity e) place = { return e ? num_for_edict(e) - num_for_edict(first) : -1; };
void(entity e) at = { print(ftos(place(e)), " "); };

void(entity e, .entity link) chained =
{
	while (e) { at(e); e = e.link; }
	print("\n");
};

void(entity *list, int count) listed =
{
	local int i;
	for (i = 0; i < count; i++)
		at(list[i]);
	print(itos(count), list[count] ? " more" : " end", "\n");
};

// The lines of an entity's text that are the test's own fields.
void(entity e) saved =
{
	local float i, n;
	n = tokenizebyseparator(generateentitydata(e), "\n");
	for (i = 0; i < n; i++)
		if (substring(argv(i), 0, 3) == "\"t_" || substring(argv(i), 0, 2) == "\"o")
			print(argv(i), "\n");
};

void() found =
{
	local entity a, b, c, d;
	print("found\n");
	first = a = spawn(); b = spawn(); c = spawn(); d = spawn();
	// FTEBI-15.1: a new entity takes the next number
	at(b); at(c); at(d); print("\n");
	a.t_name = "pear"; b.t_name = "apple"; c.t_name = "pear"; d.t_name = "";
	a.t_float = 5; b.t_float = 6; c.t_float = 8.5; d.t_float = -0;
	// FTEBI-15.3: the first after an entity
	at(find(world, t_name, "pear")); at(find(a, t_name, "pear")); at(find(c, t_name, "pear"));
	at(find(world, t_name, "PEAR")); print("\n");
	at(findfloat(a, t_float, 6)); at(findfloat(b, t_float, 6)); at(findfloat(world, t_float, 8.5));
	at(findflags(world, t_float, 4)); at(findflags(b, t_float, 8)); at(findflags(world, t_float, 16)); print("\n");
	a.t_entity = b; c.t_entity = b;
	at(findfloat(world, t_entity, b)); at(findfloat(a, t_entity, b)); print("\n");
	at(nextent(a)); at(nextent(d)); print("\n");
	// FTEBI-15.4: chains go from the last to the first
	chained(findchain(t_name, "pear"), chain); chained(findchain(t_name, "pear", t_link), t_link);
	chained(findchain(t_name, ""), chain);
	chained(findchainfloat(t_float, 6), chain); chained(findchainflags(t_float, 4), chain);
	chained(findchainflags(t_float, 12, t_link), t_link);
};

void() lists =
{
	local entity a, b, c;
	local int n;
	local entity *list;
	print("lists\n");
	a = first; b = nextent(a); c = nextent(b);
	// FTEBI-15.5: every entity whose field has a value
	list = find_list(t_name, "pear", 1, n); listed(list, n);
	list = find_list(t_float, 6, 2, n); listed(list, n);
	a.t_vector = '1 2 3'; c.t_vector = '1 2 3'; b.t_vector = '1 2 4';
	list = find_list(t_vector, '1 2 3', 3, n); listed(list, n);
	list = find_list(t_entity, b, 4, n); listed(list, n);
	list = find_list(t_name, "none", 1, n); listed(list, n);
	list = find_list(t_name, "pear", 77, n); print(itos(n), list ? " some\n" : " none\n");
};

void() near =
{
	local entity a, b, c;
	local entity *list;
	local int n;
	print("near\n");
	a = first; b = nextent(a); c = nextent(b);
	a.solid = b.solid = c.solid = 1;
	setsize(a, '-8 -8 -8', '8 8 8'); setsize(b, '0 0 0', '32 0 0'); setsize(c, '0 0 0', '0 0 0');
	setorigin(a, '0 0 0'); setorigin(b, '40 0 0'); setorigin(c, '0 0 90');
	// FTEBI-15.6: by the middle of the box
	chained(findradius('0 0 0', 56), chain); chained(findradius('0 0 0', 55), chain);
	chained(findradius('0 0 0', 90, t_link), t_link);
	c.solid = 0; chained(findradius('0 0 0', 90), chain);
	c.flags = 16384; chained(findradius('0 0 0', 90), chain); c.flags = 0;
	cvar_set("sv_gameplayfix_blowupfallenzombies", "1"); chained(findradius('0 0 90', 1), chain);
	cvar_set("sv_gameplayfix_blowupfallenzombies", "0");
	cvar_set("sv_gameplayfix_findradiusdistancetobox", "1");
	chained(findradius('0 0 0', 40), chain); chained(findradius('0 0 0', 39), chain);
	chained(findradius('80 0 0', 8), chain); chained(findradius('80 0 0', 7), chain);
	cvar_set("sv_gameplayfix_findradiusdistancetobox", "0");
	c.solid = 1;
	list = findradius_list('0 0 0', 10, n); listed(list, n);
	list = findradius_list('0 0 90', 10, n); listed(list, n);
};

void() lives =
{
	local entity a, b, c;
	local float was;
	print("lives\n");
	a = spawn(); b = spawn();
	b.t_name = "kept"; b.t_float = 7; b.nextthink = 100; b.classname = "thing"; b.model = "x"; b.skin = 3;
	// FTEBI-15.9: what is left of an entity that is removed
	line(wasfreed(b)); remove(b); line(wasfreed(b));
	quoted(b.t_name); quoted(b.classname); quoted(b.model); line(b.t_float); line(b.nextthink); line(b.skin);
	at(nextent(a)); print("\n");
	remove(world); remove(b);
	// FTEBI-15.1: a number is used again when it has been free for a while
	c = spawn(); line(c == b); quoted(c.t_name); removeinstant(c);
	c = spawn(); line(place(c) - place(b));
	// FTEBI-15.7: an entity of a number
	was = 9; b = respawnedict(num_for_edict(a), was); line(b == a); line(was); line(wasfreed(a));
	remove(a); was = 9; b = respawnedict(num_for_edict(a), was); line(b == a); line(was); line(wasfreed(a));
	line(num_for_edict(edict_num(0))); line(edict_num(num_for_edict(a)) == a); line(num_for_edict(edict_num(9999999)));
	line(num_for_edict(edict_num(-1)));
	// FTEBI-15.10: a copy of every field
	a.t_name = "copied"; a.t_vector = '7 8 9'; a.t_float = 3;
	c = copyentity(a); quoted(c.t_name); print(vtos(c.t_vector), "\n");
	c.t_float = 4; copyentity(a, c); line(c.t_float);
	remove(c);
	// FTEBI-15.8: an entity that nobody may write
	line(entityprotection(a, 1)); line(entityprotection(a, 0)); line(entityprotection(a, 5));
	a.t_float = 12; line(a.t_float);
	remove(a);
};

float touches;
void() counted = { touches++; print("touched by "); line(other == nextent(self)); };

void() touching =
{
	local entity a, b;
	print("touching\n");
	a = spawn(); b = spawn();
	a.solid = 1; a.touch = counted; setsize(a, '-8 -8 -8', '8 8 8'); setorigin(a, '500 0 0');
	b.solid = 2; setsize(b, '-8 -8 -8', '8 8 8'); setorigin(b, '900 0 0');
	// FTEBI-15.11: an entity touches the triggers it is in
	touchtriggers(b); line(touches); touchtriggers(b, '500 0 4'); line(touches); print(vtos(b.origin), "\n");
	self = b; touchtriggers(); line(touches); self = world;
	remove(a); remove(b);
};

void(string name, entity e) one =
{
	local float n;
	n = findentityfield(name);
	print(entityfieldname(n), " "); print(ftos(entityfieldtype(n)), " "); quoted(getentityfieldstring(n, e));
};

void(string name, string s, entity e) put =
{
	print(ftos(putentityfieldstring(findentityfield(name), e, s)), " "); one(name, e);
};

void() reflected =
{
	local entity e;
	local .float by_number;
	print("reflected\n");
	e = spawn();
	// FTEBI-16.1: a field by its place in the list
	line(findentityfield("no such field")); quoted(entityfieldname(99999));
	line(entityfieldtype(99999)); quoted(getentityfieldstring(99999, e)); line(putentityfieldstring(99999, e, "1"));
	by_number = entityfieldref(findentityfield("t_float")); e.by_number = 6; line(e.t_float);
	// FTEBI-16.2: the text of a value
	// FTEBI-16.7: a field that is not set has no text
	one("t_float", e); one("t_name", e); one("t_vector", e);
	e.t_float = 0.1; one("t_float", e); e.t_float = 1234567; one("t_float", e); e.t_float = -0.000001; one("t_float", e);
	e.t_name = "a\\b\n\"q\""; one("t_name", e);
	e.t_vector = '1 2.5 -3'; one("t_vector", e); e.t_vector = '0 2 3'; one("t_vector", e);
	e.t_entity = world; one("t_entity", e); e.t_function = found; one("t_function", e);
	e.t_int = -5i; one("t_int", e); e.t_double = 0.1; one("t_double", e); e.t_uint = 4000000000u; one("t_uint", e);
	// FTEBI-16.3: a value from text
	put("t_name", "x\\ny\\\\z", e); put("t_vector", "4 5 6", e); put("t_vector", "7 8", e); put("t_vector", " 1  2 3 4", e);
	put("t_function", "lists", e); put("t_function", "none", e); put("t_function", "", e);
	put("t_entity", "3", e); put("t_entity", "entity 2", e);
	// FTEBI-16.4: numbers from text
	put("t_float", "12", e); put("t_float", "12.5x", e); put("t_float", "abc", e); put("t_float", "0x10", e);
	put("t_int", "17", e); put("t_int", "0x11", e); put("t_int", "-3", e); put("t_int", "1.5", e);
	put("t_uint", "4000000000", e); put("t_double", "2.25", e); put("t_long", "-9000000000", e); put("t_wide", "9000000000", e);
	remove(e);
};

void() texts =
{
	local entity e, f;
	local string s;
	print("texts\n");
	e = spawn();
	e.t_name = "one\ntwo"; e.t_float = 2; e.t_vector = '1 2 3'; e.t_function = lists; e.t_int = 4i; e.origin = '5 6 7';
	// FTEBI-16.5: an entity as text
	saved(e);
	s = generateentitydata(e);
	f = spawn();
	// FTEBI-16.6: an entity from text
	line(parseentitydata(f, s) == strlen(s) - 1); saved(f);
	s = "{ \"t_float\" \"8\" } { \"t_name\" \"next\" }";
	line(parseentitydata(f, s)); saved(f); line(parseentitydata(f, s, 17)); saved(f);
	line(parseentitydata(f, "")); line(parseentitydata(f, "  ")); line(parseentitydata(f, "word"));
	line(parseentitydata(f, "{ \"_note\" \"1\" \"no_such\" \"2\" \"t_float\" \"3\" }")); saved(f);
	line(parseentitydata(f, "// note\n{ /* and */ t_float 11 }")); saved(f);
	remove(e); remove(f);
	line(loadfromdata("")); line(loadfromdata("{\"t_name\" \"loaded\" \"t_float\" \"31\"}{\"t_name\" \"loaded\"}"));
	e = find(world, t_name, "loaded"); line(e.t_float); f = find(e, t_name, "loaded"); line(f.t_float); line(f != world);
	remove(e); remove(f);
	line(loadfromfile("none.ent"));
};

void() test =
{
	cvar_set("developer", "0");
	found(); lists(); near(); lives(); touching(); reflected(); texts();
	cvar_set("developer", "1");
};
