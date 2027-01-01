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
string(string s, ...) strcat = #0;
string(float) ftos = #0;
string(entity e) generateentitydata = #0;
string(float fieldnum, entity ent) getentityfieldstring = #0;
string(int) itos = #0;
float(string s) loadfromdata = #0;
float(string s) loadfromfile = #0;
entity(entity) nextent = #0;
float() numentityfields = #0;
float(entity ent) num_for_edict = #0;
float(entity e, string s, optional float offset) parseentitydata = #0;
void(string text,...) print = #0;
float(float fieldnum, entity ent, string s) putentityfieldstring = #0;
void(entity e) makestatic = #0;
void(entity) remove = #0;
void(entity e) removeinstant = #0;
entity(float entnum, optional __out float wasspawned) respawnedict = #0;
void(entity ent, vector neworg) setorigin = #0;
void(entity e, string m) setmodel = #0;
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
.void() t_other; .__int64 t_long; .string t_second; .float *t_pointer; ..float t_field; .float _x;
.float light_lev, drawflags, uniquespawnid, dimension_solid, pvsflags; .float(entity who, float sendflags) SendEntity;

class thing_t { float t_count; };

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
		if (substring(argv(i), 0, 3) == "\"t_" || substring(argv(i), 0, 3) == "\"_x" || substring(argv(i), 0, 2) == "\"o")
			print(argv(i), "\n");
};

// The lines of an entity's text that are a class's fields.
void(entity e) classes =
{
	local float i, n;
	n = tokenizebyseparator(generateentitydata(e), "\n");
	for (i = 0; i < n; i++)
		if (strlen(argv(i)) > 1 && substring(argv(i), -3, 3) == "\"4\"")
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

void(string s, entity e) parsed = { line(parseentitydata(e, s)); saved(e); };

void() more_values =
{
	local entity a, b, c;
	local entity *list;
	local int n;
	local string long, pear;
	local float zero;
	print("more values\n");
	a = spawn(); b = spawn(); c = spawn(); first = a;
	zero = 0; zero = zero * -1;
	// FTEBI-15.3, FTEBI-15.5: texts that the program makes, and numbers that are the same
	pear = strcat("pe", "ar"); a.t_name = strcat("app", "le"); b.t_name = strcat("pea", "r"); c.t_name = "";
	at(find(a, t_name, pear)); at(find(b, t_name, "")); print("\n"); list = find_list(t_name, pear, 1, n); listed(list, n);
	a.t_double = 0.5; b.t_double = 1.5; c.t_double = 0.5;
	a.t_vector = '1 2 3'; b.t_vector = '4 5 6'; c.t_vector = '1 2 3'; c.t_vector_z = 3;
	a.t_float = 77; b.t_float = zero; c.t_float = 77;
	chained(findchain(t_name, pear), chain); print("\n");
	cvar_set("developer", "1"); at(find(a, t_name, "")); cvar_set("developer", "0"); print("\n");
	n = 0i; list = find_list(t_double, 0.5d, 12, n); listed(list, n);
	list = find_list(t_float, 77, 2, n); listed(list, n);
	a.t_vector_x = 0; b.t_vector = '1 2 3'; b.t_vector_x = zero; list = find_list(t_vector, '0 2 3', 3, n); listed(list, n);
	b.t_double = 0; b.t_double = b.t_double * -1; list = find_list(t_double, 0d, 12, n);
	while (n > 0i && list[n - 1i] != b) n--;
	print(n > 0i ? "found\n" : "none\n");
	a.t_second = "mark"; a.t_bits = zero; b.t_bits = 4; c.t_bits = 4;
	// FTEBI-16.9: every field there is, the engine's too, but not the one without a name
	float place_of_field;
	for (place_of_field = 0; place_of_field < numentityfields(); place_of_field++)
	{
		if (strlen(entityfieldname(place_of_field)) == 0) continue;
		print(entityfieldname(place_of_field), " "); line(entityfieldtype(place_of_field));
	}
	// FTEBI-16.1: how many fields there are
	line(entityfieldname(numentityfields() - 1) != ""); line(entityfieldname(numentityfields()) != "");
	// FTEBI-16.2: the longest text, a zero with a sign, and the types that no map has
	long = strcat("0123456789", "0123456789"); while (strlen(long) < 5000) long = strcat(long, long);
	a.t_name = long; line(strlen(getentityfieldstring(findentityfield("t_name"), a)));
	a.t_float = zero; one("t_float", a); a.t_vector = '0 0 0'; a.t_vector_x = zero; one("t_vector", a);
	a.t_pointer = (float*)0x1234i; one("t_pointer", a); a.t_field = t_float; one("t_field", a); put("t_field", "t_bits", a);
	put("t_field", "nothing", a); put("t_pointer", "12", a);
	// FTEBI-16.7: what a new entity has is not told
	one("drawflags", b); one("dimension_solid", b); b.drawflags = 3; b.dimension_solid = 7; one("drawflags", b); one("dimension_solid", b);
	b.uniquespawnid = 12; one("uniquespawnid", b);
	remove(a); remove(b); remove(c);
};

void() more_texts =
{
	local entity e;
	local thing_t t;
	print("more texts\n");
	e = spawn();
	// FTEBI-16.6: a brace in an entity, comments, words without spaces, and lines that end a text
	parsed("{ \"t_float\" \"1\" { \"t_float\" \"2\" } \"t_name\" \"x\" }", e);
	parsed("{ /* t_name */ t_float 11 }", e); parsed("{t_float 3}", e); parsed("{t_float\"4\"}", e);
	parsed("{ \"t_name\" \"one\ntwo\" }", e); parsed("{ \"t_name\" \"one\\\"\n\"t_float\" \"6\" }", e);
	parsed("{ \"angle\" \"90\" }", e); print(vtos(e.angles), "\n"); parsed("{ \"light\" \"150\" }", e); line(e.light_lev);
	cvar_set("developer", "1"); parsed("{ \"sky\" \"a\" \"fog\" \"b\" \"nothing\" \"c\" }", e); cvar_set("developer", "0");
	// FTEBI-16.5: a short name, and a field of a class
	e._x = 5; if (find(world, t_second, "nothing")) print("found\n"); saved(e);
	remove(e);
	t = spawn(thing_t); t.t_count = 4; classes(t); t.classname = "other"; classes(t); remove(t);
};

void() more_places =
{
	local entity a, b, c;
	local entity *list;
	local int n;
	local float i;
	print("more places\n");
	a = spawn(); b = spawn(); c = spawn(); first = a;
	// FTEBI-15.9: removed twice, and the fields of what is sent
	a.pvsflags = 3; a.nextthink = 9; remove(a); line(a.pvsflags); a.nextthink = 5; remove(a); line(a.nextthink);
	a = respawnedict(num_for_edict(a));
	// FTEBI-15.6: what the list measures, from each side
	a.solid = b.solid = c.solid = 1;
	setsize(a, '-8 -8 -8', '8 8 8'); setorigin(a, '3000 0 0');
	setsize(b, '-4 -4 -4', '24 4 4'); setorigin(b, '3000 300 0');
	setsize(c, '-1 -1 -1', '1 1 1'); setorigin(c, '3.5 1 -2');
	for (i = 0; i < 24; i++)
	{
		list = findradius_list([2990 + i, 0, 0], 3 * i, n); print(itos(n), " ");
		list = findradius_list([2990 + i, 300, 0], 300 * i, n); print(itos(n), " ");
		list = findradius_list([i - 12, 1, -2], 4, n); print(itos(n), " ");
		list = findradius_list([3.5, i - 12, -2], 3, n); print(itos(n), i % 6 == 5 ? "\n" : " ");
	}
	// FTEBI-15.6: an entity that is put elsewhere without a link is found in neither place
	setorigin(c, '1000 2000 0'); c.origin = '5000 2000 0';
	list = findradius_list('5000 2000 0', 100, n); print(itos(n), " ");
	list = findradius_list('1000 2000 0', 100, n); print(itos(n), "\n");
	// FTEBI-15.11: without a place the entity stays
	setorigin(a, '3000 0 0'); setorigin(b, '2000 0 0'); touchtriggers(a); print(vtos(a.origin), "\n");
	remove(a); remove(b); remove(c);
};

void() refused =
{
	local entity e;
	local entity *list;
	local int before, after;
	local float n, drawn;
	print("refused\n");
	// FTEBI-15.8: what places an entity leaves a protected one, and a free one, as it is
	n = 2980; e = respawnedict(n);
	setsize(e, '-1 -1 -1', '1 1 1'); setorigin(e, '10 20 30'); entityprotection(e, 1);
	setorigin(e, '1 2 3'); setsize(e, '-5 -5 -5', '5 5 5'); setmodel(e, "");
	print(vtos(e.origin), vtos(e.mins), vtos(e.maxs), "\n");
	entityprotection(e, 0); setorigin(e, '1 2 3'); setsize(e, '-5 -5 -5', '5 5 5');
	print(vtos(e.origin), vtos(e.mins), vtos(e.maxs), "\n");
	remove(e); setsize(e, '-2 -2 -2', '2 2 2'); setmodel(e, ""); print(vtos(e.mins), "\n");
	// FTEBI-15.9: an entity that is made static is freed as `remove` frees it
	e = respawnedict(n); drawn = e.uniquespawnid; e.pvsflags = 3; e.nextthink = 5; e.solid = 1;
	makestatic(e); line(wasfreed(e)); line(e.pvsflags); line(e.nextthink); line(e.solid);
	makestatic(e); makestatic(world); line(wasfreed(world));
	e = respawnedict(n); line(e.uniquespawnid - drawn);
	// FTEBI-16.7: fields that a new entity has another value in, at 0
	quoted(getentityfieldstring(findentityfield("drawflags"), e)); e.drawflags = 0;
	quoted(getentityfieldstring(findentityfield("drawflags"), e)); e.drawflags = 1;
	quoted(getentityfieldstring(findentityfield("drawflags"), e)); e.dimension_solid = 0;
	quoted(getentityfieldstring(findentityfield("dimension_solid"), e));
	// FTEBI-15.6: an entity that was never put into the map is not in the list
	list = findradius_list('0 0 0', 64, before); e.solid = 1;
	list = findradius_list('0 0 0', 64, after); print(itos(after - before), "\n");
	setorigin(e, '0 0 0'); list = findradius_list('0 0 0', 64, after); print(itos(after - before), "\n");
	remove(e);
};

void() last =
{
	local float was;
	print("last\n");
	// FTEBI-15.7: a number that was never used
	was = 9; line(num_for_edict(respawnedict(3000, was))); line(was); line(num_for_edict(edict_num(3000)));
	line(num_for_edict(edict_num(3001))); was = 9; line(num_for_edict(respawnedict(3001, was))); line(was);
	was = 9; respawnedict(2990, was); line(was); remove(edict_num(2990)); remove(edict_num(3000)); remove(edict_num(3001));
};

void() test =
{
	cvar_set("developer", "0");
	found(); lists(); near(); lives(); touching(); reflected(); texts();
	more_values(); more_texts(); more_places(); refused(); last();
	cvar_set("developer", "1");
};
