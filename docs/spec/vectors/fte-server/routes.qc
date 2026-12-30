// SPDX-License-Identifier: GPL-3.0-or-later
// The way from one place of the room to another, by the waypoints of data/room.way.

float answers;
entity walker;

void(entity ent, vector dest, int numnodes, nodeslist_t *nodelist) told =
{
	print(ent.classname, " to ", vtos(dest), " by ", itos(numnodes), "\n");
	for (int i = 0i; i < numnodes; i += 1i)
	{
		// The flags of the first waypoint are whatever was in FTE's memory.
		print("  ", vtos(nodelist[i].dest), " ", ftos(nodelist[i].radius));
		if (i != numnodes - 2i || numnodes == 2i)
			print(" ", itos(nodelist[i].linkflags));
		print("\n");
	}
	memfree(nodelist);
	answers += 1;
};

void(string name, vector from, vector to, int denied) ways =
{
	float before = answers;
	print("== ", name, "\n");
	setorigin(walker, from);
	route_calculate(walker, to, denied, told);
	print("asked\n");
	setorigin(walker, '1 2 3');
	while (answers == before)
		sleep(0.1);
};

void() test =
{
	walker = spawn();
	walker.classname = "walker";
	// spec FTEBI-42.2, FTEBI-42.5, FTEBI-42.6
	ways("the cheapest", '40 40 40', '450 450 100', 0i);
	ways("back", '450 450 100', '40 40 40', 0i);
	// spec FTEBI-42.4
	ways("within a radius", '60 50 40', '420 440 110', 0i);
	ways("behind a wall", '450 370 20', '450 450 70', 0i);
	ways("in a wall", '450 450 20', '40 40 40', 0i);
	// spec FTEBI-42.5
	ways("not that way", '40 40 40', '450 450 100', 2i);
	ways("neither way", '40 40 40', '450 450 100', 3i);
	ways("not by the last", '40 40 40', '450 450 100', 260i);
	ways("nothing leads there", '40 40 40', '20 500 200', 0i);
	ways("from there", '450 370 30', '200 40 40', 0i);
	ways("nowhere to go", '40 40 40', '40 40 40', 0i);
	// spec FTEBI-42.6
	route_calculate(walker, '40 40 40', 0i, __NULL__);
	localcmd("route_reload\n");
	sleep(0.2);
	ways("read again", '40 40 40', '200 40 40', 0i);
};
