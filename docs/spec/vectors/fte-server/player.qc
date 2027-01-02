// SPDX-License-Identifier: GPL-3.0-or-later
// Players that the program moves by commands of its own, with runstandardplayerphysics.

void(string text,...) print = #0;
string(vector) vtos = #0;
string(string s) precache_model = #0;
string(float) ftos = #0;
entity() spawn = #0;
void(entity) remove = #0;
void(entity ent, vector neworg) setorigin = #0;
void(entity e, vector min, vector max) setsize = #0;
void(string cvarname, string valuetoset) cvar_set = #0;
void(entity ent) runstandardplayerphysics = #0;
entity() spawnclient = #0;

const float SOLID_NOT = 0, SOLID_TRIGGER = 1, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3, SOLID_LADDER = 20;
const float MOVETYPE_NONE = 0, MOVETYPE_WALK = 3, MOVETYPE_FLY = 5, MOVETYPE_NOCLIP = 8;
const float MOVETYPE_WALLWALK = 31, MOVETYPE_6DOF = 30;
const float JUMP = 2;

float input_timelength, input_buttons, input_impulse;
vector input_angles, input_movevalues;
.float maxspeed, gravity, pmove_flags, skin;
.vector gravitydir;

entity player;

// A level that goes on after it has settled needs the player's model.
void() worldspawn = { precache_model("progs/player.mdl"); };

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

// The settings that only a client's command reads (PRULE-2.27). A bot has one in each frame, and
// then the builtin has them too. So each setting is given in one frame and tried in the next.
float turn, called, is_given;

void(string name, string value, void() trial) with =
{
	called++;
	if (called != turn)
		return;
	if (!is_given)
	{
		cvar_set(name, value);
		return;
	}
	print("== ", name, " ", value, "\n");
	trial();
	cvar_set(name, "");
};

void() stairs =
{
	local entity s = spawn(); s.classname = "stair"; s.solid = SOLID_BBOX;
	setsize(s, '-40 -40 0', '40 40 16'); setorigin(s, '200 100 0');
	placed('130 100 30', MOVETYPE_WALK); player.velocity = '300 0 0';
	moves("up", '0 0 0', '400 0 0', 0, 0.05, 3);
	placed('200 100 40', MOVETYPE_WALK);
	moves("down", '0 0 0', '400 0 0', 0, 0.05, 5);
	remove(s);
};
void() steep_stairs =
{
	local entity s = spawn(); s.classname = "stair"; s.solid = SOLID_BBOX;
	setsize(s, '-40 -40 0', '40 40 30'); setorigin(s, '200 100 0');
	placed('130 100 24', MOVETYPE_WALK);
	moves("up", '0 0 0', '400 0 0', 0, 0.05, 4);
	remove(s);
};
void() jumps =
{
	placed('100 100 24', MOVETYPE_WALK); player.velocity = '300 0 0';
	moves("jumps", '0 0 0', '400 0 0', JUMP, 0.1, 8);
	placed('100 100 24', MOVETYPE_WALK); player.velocity = '0 0 -100';
	moves("falling", '0 0 0', '0 0 0', JUMP, 0.05, 2);
	placed('100 100 24', MOVETYPE_WALK); player.velocity = '0 0 100';
	moves("rising", '0 0 0', '0 0 0', JUMP, 0.05, 2);
};
void() air =
{
	placed('100 100 60', MOVETYPE_WALK); player.velocity = '320 0 0';
	moves("turns", '0 95 0', '400 0 0', 0, 0.05, 3);
	placed('100 100 60', MOVETYPE_WALK); player.velocity = '320 0 0';
	moves("faster", '0 0 0', '400 0 0', 0, 0.05, 2);
};
void() wall =
{
	placed('470 100 60', MOVETYPE_WALK); player.velocity = '300 100 0';
	moves("jumps", '0 0 0', '0 0 0', JUMP, 0.05, 4);
	placed('470 100 60', MOVETYPE_WALK); player.velocity = '150 0 0';
	moves("slow", '0 0 0', '0 0 0', JUMP, 0.05, 4);
	placed('470 100 60', MOVETYPE_WALK); player.velocity = '300 100 0';
	moves("no button", '0 0 0', '0 0 0', 0, 0.05, 4);
};
void() ground =
{
	placed('100 100 24', MOVETYPE_WALK);
	moves("walks", '0 0 0', '400 0 0', 0, 0.05, 3);
	moves("jumps", '0 0 0', '400 0 0', JUMP, 0.05, 3);
	placed('420 440 88', MOVETYPE_WALK);
	moves("walks off", '0 180 0', '400 0 0', 0, 0.05, 6);
};
void() edge =
{
	placed('392 440 88', MOVETYPE_WALK); player.velocity = '-200 0 0';
	moves("the edge", '0 0 0', '0 0 0', 0, 0.02, 5);
};
void() sea =
{
	placed('64 440 30', MOVETYPE_WALK);
	moves("sinks", '0 0 0', '0 0 0', 0, 0.05, 3);
};
void() sky =
{
	placed('100 100 100', MOVETYPE_FLY); player.velocity = '200 0 0';
	moves("flies", '0 0 0', '0 0 0', 0, 0.05, 3);
	placed('100 100 100', MOVETYPE_6DOF); player.velocity = '200 0 0';
	moves("turns", '0 0 0', '0 0 0', 0, 0.05, 2);
};

void() settings =
{
	called = 0;
	with("pm_airstep", "", stairs);
	with("pm_airstep", "1", stairs);
	with("pm_stepdown", "1", stairs);
	// the level has its own from its start
	with("pm_stepheight", "40", steep_stairs);
	with("pm_autobunny", "", jumps);
	with("pm_autobunny", "1", jumps);
	with("pm_bunnyfriction", "1", jumps);
	with("pm_ktjump", "0.5", jumps);
	with("pm_ktjump", "3", jumps);
	with("pm_bunnyspeedcap", "", air);
	with("pm_bunnyspeedcap", "1", air);
	with("pm_bunnyspeedcap", "0.5", air);
	with("pm_walljump", "", wall);
	with("pm_walljump", "1", wall);
	with("pm_walljump", "2", wall);
	with("pm_slidefix", "", ground);
	with("pm_slidefix", "1", ground);
	with("pm_pground", "1", ground);
	with("pm_slidyslopes", "1", ground);
	with("pm_edgefriction", "", edge);
	with("pm_edgefriction", "4", edge);
	with("pm_edgefriction", "1", edge);
	with("pm_watersinkspeed", "200", sea);
	with("pm_flyfriction", "", sky);
	with("pm_flyfriction", "1", sky);
	if (is_given)
		turn++;
	is_given = !is_given;
};

void() falls =
{
	// spec FTEBI-21.55, PRULE-2.26
	title("gravity");
	placed('100 100 24', MOVETYPE_WALK); player.gravitydir = '1 0 0';
	moves("falls aside", '0 0 0', '0 0 0', 0, 0.05, 4);
	placed('495 100 60', MOVETYPE_WALK); player.gravitydir = '1 0 0';
	moves("walks the wall", '0 0 0', '0 200 0', 0, 0.05, 4);
	title("fast");
	placed('130 100 60', MOVETYPE_WALK); player.velocity = '1500 0 0';
	moves("fast", '0 0 0', '400 0 0', 0, 0.02, 4);
};

float waited;

// FTE has no settings for a move until the level has settled, which takes two frames.
void() everything =
{
	waited++;
	if (waited < 4)
		return;
	if (turn)
	{
		settings();
		if (turn <= called)
			return;
		cvar_set("sv_nqplayerphysics", "auto");
		test_frames = 0;
		return;
	}
	cvar_set("sv_nqplayerphysics", "0");
	player = spawn(); player.classname = "player"; player.solid = SOLID_SLIDEBOX; player.health = 100;
	setsize(player, '-16 -16 -24', '16 16 32');
	grounds();
	walls();
	waters();
	ways();
	falls();
	spawnclient();
	turn = 1;
};

void() test =
{
	test_frame = everything;
	test_frames = 1;
};
