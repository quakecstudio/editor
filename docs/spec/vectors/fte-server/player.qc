// SPDX-License-Identifier: GPL-3.0-or-later
// Players that the program moves by commands of its own, with runstandardplayerphysics.

const float SOLID_NOT = 0, SOLID_TRIGGER = 1, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3, SOLID_LADDER = 20;
const float MOVETYPE_NONE = 0, MOVETYPE_WALK = 3, MOVETYPE_FLY = 5, MOVETYPE_NOCLIP = 8;
const float MOVETYPE_WALLWALK = 31, MOVETYPE_6DOF = 30;
const float JUMP = 2;

float input_timelength, input_buttons, input_impulse;
vector input_angles, input_movevalues;
.float maxspeed, gravity, pmove_flags, skin;
.vector gravitydir;

entity player;

void(string s) title = { print("== ", s, "\n"); };

void() touched = { print(self.classname, " touches ", other.classname, "\n"); };

void(vector at, float kind) placed =
{
	player.movetype = kind;
	player.velocity = '0 0 0'; player.flags = 0; player.pmove_flags = 0;
	player.teleport_time = 0; player.gravity = 0; player.gravitydir = '0 0 0'; player.maxspeed = 0;
	setorigin(player, at); player.oldorigin = at;
};

void(string what) told =
{
	print(what, " ", vtos(player.origin), " ", vtos(player.velocity), " ", vtos(player.v_angle), " ");
	print(ftos(player.flags), " ", ftos(player.pmove_flags), " ");
	print(ftos(player.waterlevel), " ", ftos(player.watertype), "\n");
};

void(string what, vector looks, vector goes, float presses, float long, float count) moves =
{
	for (float i = 0; i < count; i++)
	{
		input_angles = looks; input_movevalues = goes; input_buttons = presses; input_timelength = long;
		runstandardplayerphysics(player);
		told(what);
	}
};

void() grounds =
{
	title("ground");
	// spec FTEBI-21.46, FTEBI-21.52, FTEBI-21.54
	placed('100 100 40', MOVETYPE_WALK);
	moves("falls", '0 0 0', '0 0 0', 0, 0.05, 6);
	moves("runs", '0 0 0', '400 0 0', 0, 0.05, 6);
	moves("strafes", '0 30 0', '200 200 0', 0, 0.02, 3);
	moves("stops", '0 30 0', '0 0 0', 0, 0.05, 8);
	player.maxspeed = 100; moves("slow", '20 90 0', '-400 0 0', 0, 0.1, 4);
	title("jump");
	// spec FTEBI-21.53
	placed('100 100 24', MOVETYPE_WALK); player.maxspeed = 0;
	moves("lands", '0 0 0', '0 0 0', 0, 0.05, 2);
	moves("jumps", '0 45 0', '300 0 0', JUMP, 0.05, 4);
	moves("hangs", '0 135 0', '300 0 0', JUMP, 0.1, 6);
	moves("again", '0 135 0', '0 0 0', 0, 0.05, 1);
	moves("again", '0 135 0', '0 0 0', JUMP, 0.05, 2);
	title("light");
	placed('100 100 60', MOVETYPE_WALK); player.gravity = 0.25;
	moves("light", '0 0 0', '0 0 0', 0, 0.1, 3);
};

void() walls =
{
	title("wall");
	// spec FTEBI-21.50
	placed('460 100 24', MOVETYPE_WALK);
	moves("slides", '0 30 0', '400 0 0', 0, 0.05, 6);
	title("corner");
	placed('470 40 24', MOVETYPE_WALK);
	moves("corner", '0 -45 0', '400 0 0', 0, 0.05, 6);
	title("edge");
	placed('420 450 88', MOVETYPE_WALK);
	moves("edge", '0 180 0', '400 0 0', 0, 0.05, 8);
	title("step");
	// spec FTEBI-21.51
	local entity s = spawn(); s.classname = "stair"; s.solid = SOLID_BBOX; s.touch = touched;
	setsize(s, '-40 -40 0', '40 40 16'); setorigin(s, '200 100 0');
	placed('130 100 24', MOVETYPE_WALK);
	moves("steps", '0 0 0', '400 0 0', 0, 0.05, 6);
	placed('130 100 24', MOVETYPE_WALK); setsize(s, '-40 -40 0', '40 40 20');
	moves("steps", '0 0 0', '400 0 0', 0, 0.05, 4);
	remove(s);
	title("stuck");
	// spec FTEBI-21.48
	s = spawn(); s.classname = "block"; s.solid = SOLID_BBOX; setsize(s, '-8 -8 -8', '8 8 8'); setorigin(s, '100 100 30');
	placed('100 100 24', MOVETYPE_WALK); moves("stuck", '0 0 0', '400 0 0', 0, 0.05, 2);
	setorigin(player, '123.5 100 24'); moves("stuck", '0 0 0', '400 0 0', 0, 0.05, 2);
	remove(s);
};

void() waters =
{
	title("water");
	// spec FTEBI-21.53
	placed('64 440 30', MOVETYPE_WALK);
	moves("sinks", '0 0 0', '0 0 0', 0, 0.05, 3);
	moves("swims", '-20 -30 0', '300 0 0', 0, 0.05, 4);
	moves("rises", '0 0 0', '0 0 0', JUMP, 0.05, 3);
	moves("up", '0 0 0', '0 0 200', 0, 0.05, 3);
	placed('110 440 20', MOVETYPE_WALK);
	moves("leaves", '0 -90 0', '400 0 0', JUMP, 0.05, 8);
};

void() ways =
{
	title("fly");
	// spec FTEBI-21.49
	placed('100 100 100', MOVETYPE_FLY);
	moves("flies", '-30 20 0', '400 100 50', 0, 0.05, 4); moves("slows", '0 0 0', '0 0 0', 0, 0.05, 3);
	title("noclip");
	placed('480 100 100', MOVETYPE_NOCLIP);
	moves("passes", '0 0 0', '400 0 0', 0, 0.05, 4); moves("slows", '0 0 0', '0 0 0', 0, 0.05, 3);
	title("none");
	placed('100 100 100', MOVETYPE_NONE); moves("still", '10 20 30', '400 0 0', JUMP, 0.05, 2);
	title("ladder");
	// spec FTEBI-21.53
	local entity l = spawn(); l.classname = "ladder"; l.solid = SOLID_BBOX; l.skin = -16;
	setsize(l, '-8 -32 0', '8 32 128'); setorigin(l, '140 100 0');
	placed('118 100 40', MOVETYPE_WALK);
	moves("climbs", '-45 0 0', '400 0 0', 0, 0.05, 5); moves("holds", '-45 0 0', '0 0 0', 0, 0.05, 3);
	moves("climbs down", '45 0 0', '400 0 0', 0, 0.05, 3); moves("lets go", '0 0 0', '0 0 0', JUMP, 0.05, 2);
	remove(l);
	title("wallwalk");
	// spec FTEBI-21.55, FTEBI-21.56
	placed('100 100 24', MOVETYPE_WALLWALK);
	moves("walks", '0 0 0', '400 0 0', 0, 0.05, 4);
	placed('470 100 24', MOVETYPE_WALLWALK);
	moves("up a wall", '0 0 0', '400 0 0', 0, 0.05, 6);
	title("six degrees");
	placed('100 100 100', MOVETYPE_6DOF);
	moves("turns", '30 45 10', '400 0 0', 0, 0.05, 3);
	title("touch");
	local entity t = spawn(); t.classname = "trigger"; t.solid = SOLID_TRIGGER; t.touch = touched;
	setsize(t, '-8 -8 -8', '8 8 8'); setorigin(t, '130 100 20');
	l = spawn(); l.classname = "post"; l.solid = SOLID_BBOX; l.touch = touched;
	setsize(l, '-8 -8 0', '8 8 60'); setorigin(l, '150 100 0');
	placed('100 100 24', MOVETYPE_WALK); moves("bumps", '0 0 0', '400 0 0', 0, 0.15, 3);
	remove(l); remove(t);
};

void() test =
{
	sleep(0.4);
	cvar_set("sv_nqplayerphysics", "0");
	player = spawn(); player.classname = "player"; player.solid = SOLID_SLIDEBOX; player.health = 100;
	setsize(player, '-16 -16 -24', '16 16 32');
	grounds();
	walls();
	waters();
	ways();
	cvar_set("sv_nqplayerphysics", "auto");
};
