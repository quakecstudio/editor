// SPDX-License-Identifier: GPL-3.0-or-later
// A program that chooses itself what is done with each entity of a level (FTEBI-49).

entity(entity e) nextent = #0;
void(entity e) remove = #0;
void(string s, ...) print = #0;
string(string format, ...) sprintf = #0;

float started;

void() initents =
{
	started = 1;
	print("@begin\n");
	print(sprintf("before the entities, at %g\n", time));
};

void() worldspawn =
{
	print("the world\n");
};

void() known =
{
	print("known\n");
};

void() SV_OnEntityNoSpawnFunction =
{
	print(sprintf("nothing for %s\n", self.classname));
};

void(void() spawner) CheckSpawn =
{
	print(sprintf("check '%s' flags %g function %g\n", self.classname, self.spawnflags, spawner != __NULL__));
	if (self.classname == "misc_model")
		remove(self);
	else if (spawner)
		spawner();
};

void() test =
{
	local entity e;
	print(sprintf("started %g\n", started));
	for (e = nextent(world); e; e = nextent(e))
	{
		if (e.classname != "")
			print(sprintf("%s stayed\n", e.classname));
	}
};
