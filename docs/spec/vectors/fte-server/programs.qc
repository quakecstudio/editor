// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that stop functions and go on with them, and that reach the program's functions and
// globals by name.
void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };

.float t_mark;
float g_float = 1.5; vector g_vector = '1 2 3'; string g_string = "text"; int g_int = 7i;
__double g_double = 2.5; __int64 g_long = 5i; entity g_entity;
float g_free, g_after; vector g_kept;
float g_watched; int g_watched_int; string g_watched_text;

float(float n) nested =
{
	local float mine = n * 2;
	local vector place = [n, mine, 0];
	print("nested ", ftos(n), "\n");
	if (n < 3)
		mine += nested(n + 1);
	else
		sleep(0.3);
	print("after ", ftos(n), " ", ftos(mine), " ", vtos(place), "\n");
	return mine;
};

void() aborted = { print("aborts\n"); abort(); print("never\n"); };

void() sleeper =
{
	local entity mine = self;
	local float before = time;
	// The two sleep for different times, so the number of frames between does not matter.
	sleep(0.25 + (self.t_mark - 5) * 0.15);
	print("sleeper ", self == mine ? "self" : "other", other == mine ? " self" : " other");
	print(time >= before + 0.2 ? " later" : " early", " ", ftos(self.t_mark), "\n");
};

void() forked =
{
	local float which = 1;
	print("fork gives ", ftos(fork(0.2)), " ", ftos(which), "\n");
	which = 2;
	abort();
};

void() twice =
{
	local float round = 0;
	if (fork())
		round = 10;
	round++;
	print("round ", ftos(round), "\n");
	abort();
};

void(string name, float delay) ordered =
{
	sleep(delay);
	print("order ", name, "\n");
};

void() threads =
{
	print("threads\n");
	// spec FTEBI-18.1, FTEBI-18.2: each runs in a thread of its own, which it stops
	if (fork(0.1)) { print("one\n"); abort(); }
	if (fork(0.15)) { aborted(); }
	line(time > 0);
	sleep(0.4);
	print("slept\n");
	// spec FTEVM-21.1, FTEVM-21.3: the functions and their locals are as they were
	line(nested(1));
	// spec FTEBI-18.3
	self = spawn(); self.t_mark = 5; other = world;
	if (fork()) { sleeper(); abort(); }
	self = spawn(); self.t_mark = 6; g_entity = self;
	if (fork()) { sleeper(); abort(); }
	self = world;
	sleep(0.1);
	remove(g_entity);
	sleep(0.5);
	if (fork()) { forked(); abort(); }
	sleep(0.5);
	if (fork()) { twice(); abort(); }
	sleep(0.3);
	// spec FTEBI-18.3: the last of the same time is the first, and each frame turns the order round
	if (fork()) { ordered("a", 0); abort(); }
	if (fork()) { ordered("b", 0); abort(); }
	if (fork()) { ordered("c", 0); abort(); }
	sleep(0.6);
	print(self == world ? "world" : "other", "\n");
};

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

void() externs =
{
	local float n;
	local vector v;
	local string s;
	local float *at;
	print("externs\n");
	// spec FTEBI-19.4
	n = externcall(0, "sum", 2, 3); line(n);
	n = externcall(-1, "sum", 4, 5); line(n);
	n = externcall(-2, "0:sum", 4, 6); line(n);
	n = externcall(-3, "sum", 4, 7); line(n);
	v = externcall(0, "many", '1 2 3', "b", 4, '5 6 7', 8, 9); print(vtos(v), "\n");
	externcall(0, "nothing", 1, 2, 3, 4, 5);
	externcall(0, "1:sum", 1, 2, 3, 4, 5);
	externcall(0, "x:sum", 1, 2);
	n = externrefcall(0, sum, 7, 8); line(n);
	// spec FTEBI-19.2, FTEBI-19.3
	n = externvalue(0, "g_float"); line(n);
	n = externvalue(-2, "g_", "float"); line(n);
	v = externvalue(0, "g_vector"); print(vtos(v), "\n");
	s = externvalue(0, "g_string"); quoted(s);
	n = externvalue(0, "g_nothing"); line(n);
	n = externvalue(1, "g_float"); line(n);
	n = externvalue(-3, "g_float"); line(n);
	at = externvalue(0, "&g_float"); line(at == &g_float); *at = 4; line(g_float);
	at = externvalue(0, "&g_nothing"); line(at == __NULL__);
	void() called = externvalue(0, "aborted"); line(called == aborted);
	externset(0, 9, "g_float"); line(g_float);
	externset(0, '4 5 6', "g_vector"); print(vtos(g_vector), "\n");
	externset(0, "new", "g_", "string"); quoted(g_string);
	externset(0, 12i, "g_int"); line(g_int);
	externset(1, 3, "g_float"); externset(-1, 10, "g_float"); line(g_float);
	externset(0, 3, "g_nothing");
	externset(0, '7 8 9', "g_vector_y"); print(vtos(g_vector), "\n");
	// spec FTEBI-19.1
	line(isfunction("0:sum")); line(isfunction("1:sum")); line(isfunction("65:sum"));
	line(isfunction(":sum")); line(isfunction("sum:"));
	callfunction(3, 4, "0:sum");
};

void() watches =
{
	print("watches\n");
	// spec FTEBI-19.5, FTEVM-22.1, FTEVM-22.2
	setwatchpoint("the float", 2, &g_watched);
	g_watched = 3; g_watched = 3; g_watched = -4.25;
	setwatchpoint("the number", 8, &g_watched_int);
	g_watched = 5; g_watched_int = 70000i;
	setwatchpoint("a null", 2, (float*)0x7ffffff0i);
	setwatchpoint("low", 8, (float*)-4i);
	g_watched_int = 5i;
};

void() test =
{
	threads(); externs(); watches();
};
