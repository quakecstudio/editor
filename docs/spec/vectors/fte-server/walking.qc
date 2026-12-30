// SPDX-License-Identifier: GPL-3.0-or-later
// Monsters that drop to the floor, step about the room and walk to a goal.

const float SOLID_NOT = 0, SOLID_TRIGGER = 1, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3;
const float MOVETYPE_NONE = 0, MOVETYPE_STEP = 4;
const float FL_FLY = 1, FL_SWIM = 2, FL_ONGROUND = 512, FL_PARTIALGROUND = 1024;

.vector gravitydir;
.float yaw_speed;
.entity goalentity;

entity wall;

void(string s) title = { print("== ", s, "\n"); };

void() touched = { print(self.classname, " touches ", other.classname, "\n"); };

entity(string name, vector at, float marks) made =
{
	local entity e = spawn();
	e.classname = name; e.movetype = MOVETYPE_STEP; e.solid = SOLID_SLIDEBOX;
	setsize(e, '-16 -16 -24', '16 16 40'); setorigin(e, at);
	e.flags = marks; e.yaw_speed = 20;
	return e;
};

void(entity e, string what, float answer) told =
{
	print(what, " ", ftos(answer), " ", vtos(e.origin), " ", ftos(e.angles_y), " ");
	print(ftos(e.flags), " ", e.groundentity.classname, "\n");
};

void(entity e, float yaw, float far) walks =
{
	local entity was = self;
	self = e;
	local float went = walkmove(yaw, far);
	self = was;
	told(e, "walks", went);
};

void(entity e, vector at) drops =
{
	local entity was = self;
	setorigin(e, at); e.flags = 0;
	self = e;
	local float fell = droptofloor();
	self = was;
	told(e, "drops", fell);
};

void() falls =
{
	local entity e = made("dog", '100 100 60', 0);
	title("droptofloor");
	// spec FTEBI-22.4
	drops(e, '100 100 60'); drops(e, '100 100 200'); drops(e, '100 100 260'); drops(e, '100 100 281');
	drops(e, '100 100 10'); drops(e, '2 100 60'); drops(e, '450 450 100'); drops(e, '272 288 130');
	cvar_set("pr_droptofloorunits", "20"); drops(e, '100 100 60'); drops(e, '100 100 40');
	cvar_set("pr_droptofloorunits", "0"); drops(e, '100 100 200');
	e.gravitydir = '1 0 0'; drops(e, '400 100 60'); e.gravitydir = '0 0 0';
	title("checkbottom");
	// spec FTEBI-22.5
	setorigin(e, '100 100 24'); print(ftos(checkbottom(e)), "\n");
	setorigin(e, '100 100 30'); print(ftos(checkbottom(e)), "\n");
	setorigin(e, '100 100 60'); print(ftos(checkbottom(e)), "\n");
	setorigin(e, '384 450 88'); print(ftos(checkbottom(e)), "\n");
	setorigin(e, '395 450 88'); print(ftos(checkbottom(e)), "\n");
	setorigin(e, '401 450 88'); print(ftos(checkbottom(e)), "\n");
	setorigin(e, '272 288 120'); print(ftos(checkbottom(e)), "\n");
	remove(e);
};

void() steps =
{
	local entity e = made("dog", '100 100 24', FL_ONGROUND);
	title("walkmove");
	// spec FTEBI-22.6, FTEBI-22.7
	walks(e, 0, 16); walks(e, 45, 16); walks(e, 90, 16); walks(e, 200, 7); walks(e, -30, 1);
	e.flags = 0; walks(e, 0, 16);
	title("walls");
	e.flags = FL_ONGROUND; setorigin(e, '30 100 24'); walks(e, 180, 10); walks(e, 180, 10); walks(e, 190, 10);
	setorigin(e, '360 450 24'); walks(e, 0, 16);
	setorigin(e, '100 100 30'); walks(e, 0, 8);
	setorigin(e, '100 100 43'); walks(e, 0, 8);
	title("edges");
	setorigin(e, '410 450 88'); walks(e, 180, 16); walks(e, 180, 16); walks(e, 180, 16);
	e.flags = FL_ONGROUND | FL_PARTIALGROUND;
	setorigin(e, '410 450 88'); walks(e, 180, 16); walks(e, 180, 16); walks(e, 180, 16); walks(e, 180, 16);
	title("flying");
	e.flags = FL_FLY; setorigin(e, '100 100 100'); walks(e, 0, 16); walks(e, 180, 200);
	e.goalentity = e.enemy = wall; setorigin(e, '100 100 100'); walks(e, 0, 16); walks(e, 0, 16);
	setorigin(e, '100 100 26'); walks(e, 0, 16);
	title("swimming");
	e.enemy = e.goalentity = world;
	e.flags = FL_SWIM; setorigin(e, '64 440 25'); walks(e, 0, 8); walks(e, 0, 60); walks(e, 270, 60);
	remove(e);
};

void() told_of_walk =
{
	local entity e = made("dog", '40 100 24', FL_ONGROUND), was = self;
	title("walkmove's trace");
	// spec FTEBI-22.7: with the last parameter the globals of a trace are set
	self = e;
	traceline('100 100 100', '100 100 0', 0, world);
	walkmove(180, 10); print(ftos(trace_fraction), " ", vtos(trace_endpos), "\n");
	walkmove(180, 100, 1); print(ftos(trace_fraction), " ", vtos(trace_endpos), "\n");
	walkmove(0, 10, 1); print(ftos(trace_fraction), " ", vtos(trace_endpos), "\n");
	self = was;
	remove(e);
	title("touches");
	e = made("dog", '100 100 24', FL_ONGROUND);
	local entity t = spawn(); t.classname = "trigger"; t.solid = SOLID_TRIGGER; t.touch = touched;
	setsize(t, '-8 -8 -8', '8 8 8'); setorigin(t, '130 100 20');
	walks(e, 0, 4); walks(e, 0, 4); walks(e, 0, 4);
	remove(e); remove(t);
};

void(entity e, entity goal, float count) goes =
{
	local entity was = self;
	e.goalentity = goal;
	self = e;
	for (float i = 0; i < count; i++) { movetogoal(12); told(e, "goes", 0); }
	self = was;
};

void() chases =
{
	local entity e, goal;
	title("movetogoal");
	// spec FTEBI-22.8, FTEBI-22.9
	goal = made("goal", '300 100 24', 0); goal.movetype = MOVETYPE_NONE;
	e = made("dog", '100 100 24', 0); goes(e, goal, 2);
	e.flags = FL_ONGROUND; e.ideal_yaw = 0; goes(e, goal, 4);
	remove(e);
	e = made("dog", '260 100 24', FL_ONGROUND); e.enemy = goal; e.ideal_yaw = 0; goes(e, goal, 3);
	remove(e); remove(goal);
	title("yaw");
	e = made("dog", '100 100 24', FL_ONGROUND);
	local entity was = self; self = e;
	e.ideal_yaw = 90; changeyaw(); told(e, "turns", 0); changeyaw(); told(e, "turns", 0);
	e.ideal_yaw = 300; changeyaw(); told(e, "turns", 0); changeyaw(); changeyaw(); told(e, "turns", 0);
	e.angles_y = 350; e.ideal_yaw = 10; changeyaw(); told(e, "turns", 0);
	self = was;
	remove(e);
};

void() test =
{
	sleep(0.4);
	wall = find(world, targetname, "wall");
	falls();
	steps();
	told_of_walk();
	chases();
};
