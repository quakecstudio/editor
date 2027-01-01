// SPDX-License-Identifier: GPL-3.0-or-later
// How a level's entities are read, chosen and spawned (FTEBI-49).

float(entity e) num_for_edict = #0;
entity(entity e) nextent = #0;
void(entity e) remove = #0;
void(string s, ...) print = #0;
string(string format, ...) sprintf = #0;
float(string name) cvar = #0;

.float number;
.int count1;
.int count;
.string mdl;
.void() think1;
.void() think2;
.float place;
.float light_lev;
string __fullspawndata;
float told;
float first;

// How many entities come after the first that the map has: a server has room for its clients before it.
float(entity e) place_of =
{
	return e ? num_for_edict(e) - first : -1;
};


void(string what) tell_self =
{
	print(sprintf("%s %s %g: number %g count %i\n", what, self.classname, place_of(self), self.number, self.count));
	print(sprintf("  origin %v angles %v light %g\n", self.origin, self.angles, self.light_lev));
	print(sprintf("  target '%s' owner %g think1 %g think2 %g flags %g\n", self.target, num_for_edict(self.owner),
		self.think1 != __NULL__, self.think2 != __NULL__, self.spawnflags));
};

void() helper = {};

void() worldspawn =
{
	print("@begin\n");
	print(sprintf("time %g data '%s'\n", time, __fullspawndata));
	tell_self("world");
};

void() seen =
{
	tell_self("seen");
	if (told < 3)
		print(sprintf("data '%s'\n", __fullspawndata));
	told += 1;
};

void() both =
{
	print("both: without the prefix\n");
};

void() spawnfunc_both =
{
	print("both: with the prefix\n");
};

void(float a, entity b) asking =
{
	print(sprintf("asking %g\n", self.number));
};

void() removed =
{
	print(sprintf("removed %g\n", place_of(self)));
	remove(self);
};

void() SV_OnEntityPreSpawnFunction =
{
	if (self && !first)
		first = num_for_edict(self);
	print(sprintf("before '%s' %g\n", self.classname, place_of(self)));
};

void() test =
{
	local entity e;
	for (e = nextent(world); e; e = nextent(e))
	{
		if (place_of(e) < 0)
			continue;
		print(sprintf("%g %s '%s' index %g solid %g type %g\n", place_of(e), e.classname, e.model, e.modelindex,
			e.solid, e.movetype));
		print(sprintf("  size %v %v\n", e.mins, e.maxs));
	}
	print(sprintf("world angles %v message '%s'\n", world.angles, world.message));
	print(sprintf("skill %g\n", cvar("skill")));
};
