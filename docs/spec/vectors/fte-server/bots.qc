// SPDX-License-Identifier: GPL-3.0-or-later
// A bot that the frames move, as Quake moves a player (FTEBI-21.34 to FTEBI-21.37).
void(string text,...) print = #0;
string(vector) vtos = #0;
string(string s) precache_model = #0;
string(float) ftos = #0;
entity() spawn = #0;
void(entity) remove = #0;
void(entity ent, vector neworg) setorigin = #0;
void(entity e, vector min, vector max) setsize = #0;
void(string cvarname, string valuetoset) cvar_set = #0;
entity() spawnclient = #0;

const float SOLID_BBOX = 2, SOLID_SLIDEBOX = 3;
const float MOVETYPE_NONE = 0, MOVETYPE_WALK = 3, MOVETYPE_FLY = 5, MOVETYPE_NOCLIP = 8;
const float FL_ONGROUND = 512, FL_WATERJUMP = 2048, FL_JUMPRELEASED = 4096;

.float pmove_flags, skin;

entity bot, thing;
// How fast the program has the bot go in each frame. The frames read no movement of a bot's.
vector push;
float frame_of, trial_of, mode, tried;
const float MANY = 1000;

// A level that goes on after it has settled needs the player's model.
void() worldspawn = { precache_model("progs/player.mdl"); };

void(vector at, float kind) placed =
{
	bot.solid = SOLID_SLIDEBOX; bot.movetype = kind; bot.health = 100;
	setsize(bot, '-16 -16 -24', '16 16 32');
	bot.velocity = '0 0 0'; bot.flags = 8 | FL_JUMPRELEASED; bot.pmove_flags = 0;
	bot.teleport_time = 0; bot.button2 = 0; bot.fixangle = 0;
	push = '0 0 0'; bot.v_angle = '0 0 0'; bot.angles = '0 0 0'; bot.punchangle = '0 0 0';
	setorigin(bot, at); bot.oldorigin = at;
};

void(vector looks, vector goes, float jumps) does =
{
	bot.v_angle = looks; push = goes; bot.button2 = jumps;
};

void(vector at, vector size, float contents) put =
{
	thing = spawn(); thing.classname = "thing"; thing.solid = SOLID_BBOX; thing.skin = contents;
	setsize(thing, size * -0.5, size * 0.5); setorigin(thing, at);
};

// Each trial starts when it is the one to try, and lasts for some frames.
void(string name, float frames, void() starts) trial =
{
	tried++;
	if (tried != trial_of)
		return;
	if (!frame_of)
	{
		print("== ", name, "\n");
		starts();
	}
	else
	{
		print(ftos(frame_of), " ", vtos(bot.origin), " ", vtos(bot.velocity), " ", vtos(bot.v_angle), " ");
		print(vtos(bot.angles), " ", ftos(bot.flags), " ", ftos(bot.pmove_flags), " ");
		print(ftos(bot.waterlevel), " ", ftos(bot.watertype), "\n");
	}
	frame_of++;
	if (frame_of <= frames)
	{
		if (push)
			bot.velocity = push + '0 0 1' * bot.velocity_z;
		return;
	}
	if (thing)
		remove(thing);
	thing = world;
	frame_of = 0;
	trial_of++;
	// The next one starts in the next frame.
	tried = MANY;
};

void() falls = { placed('100 100 60', MOVETYPE_WALK); };
void() runs = { placed('100 100 24', MOVETYPE_WALK); does('0 30 0', '300 200 0', 0); };
void() stops = { placed('100 100 24', MOVETYPE_WALK); bot.velocity = '300 0 0'; bot.flags |= FL_ONGROUND; };
void() looks = { placed('100 100 24', MOVETYPE_WALK); does('30 90 0', '0 200 0', 0); bot.punchangle = '5 2 0'; };
void() wall = { placed('470 100 24', MOVETYPE_WALK); does('0 40 0', '300 250 0', 0); };
void() stair = { placed('120 100 24', MOVETYPE_WALK); does('0 0 0', '400 0 0', 0); put('200 100 8', '80 80 16', 0); };
void() high = { placed('120 100 24', MOVETYPE_WALK); does('0 0 0', '400 0 0', 0); put('200 100 15', '80 80 30', 0); };
void() air = { placed('130 100 34', MOVETYPE_WALK); does('0 0 0', '400 0 0', 0); bot.velocity = '300 0 0'; put('200 100 8', '80 80 16', 0); };
void() edge = { placed('400 440 88', MOVETYPE_WALK); does('0 180 0', '-200 0 0', 0); };
void() slows_at_edge = { placed('392 440 88', MOVETYPE_WALK); bot.velocity = '-200 0 0'; bot.flags |= FL_ONGROUND; };
void() stuck = { placed('100 100 20', MOVETYPE_WALK); };
void() stuck_in = { placed('100 100 24', MOVETYPE_WALK); bot.oldorigin = '200 200 40'; put('100 100 30', '40 40 20', 0); };
void() sinks = { placed('64 440 30', MOVETYPE_WALK); };
void() swims = { placed('64 440 30', MOVETYPE_WALK); does('-20 -30 0', '200 -100 0', 0); };
void() leaves = { placed('100 440 24', MOVETYPE_WALK); does('0 0 0', '400 0 0', 2); };
void() leaps = { placed('100 440 30', MOVETYPE_WALK); bot.flags |= FL_WATERJUMP; bot.teleport_time = time + 0.4; bot.movedir = '50 0 0'; bot.velocity = '0 0 225'; };
void() ladder = { placed('118 100 40', MOVETYPE_WALK); does('-45 0 0', '400 0 0', 0); put('140 100 64', '16 64 128', -16); };
void() off_ladder = { placed('90 100 40', MOVETYPE_WALK); does('-45 180 0', '-100 0 0', 0); put('140 100 64', '16 64 128', -16); };
void() flies = { placed('100 100 100', MOVETYPE_FLY); does('-30 20 0', '400 100 50', 0); };
void() passes = { placed('480 100 100', MOVETYPE_NOCLIP); does('0 0 0', '400 0 0', 0); };
void() still = { placed('100 100 100', MOVETYPE_NONE); does('10 20 0', '400 0 0', 2); };
void() dead = { placed('100 100 60', MOVETYPE_WALK); does('0 50 0', '200 200 0', 0); bot.health = 0; };
void() jumps = { placed('100 100 24', MOVETYPE_WALK); does('0 0 0', '300 0 0', 2); };

void() trials =
{
	tried = 0;
	trial("falls", 6, falls);
	trial("runs", 6, runs);
	trial("stops", 6, stops);
	trial("looks", 3, looks);
	trial("wall", 6, wall);
	trial("stair", 6, stair);
	trial("high stair", 5, high);
	trial("stair in the air", 5, air);
	trial("edge", 7, edge);
	trial("slows at an edge", 5, slows_at_edge);
	trial("stuck", 3, stuck);
	trial("stuck in a thing", 3, stuck_in);
	trial("sinks", 4, sinks);
	trial("swims", 5, swims);
	trial("leaves water", 8, leaves);
	trial("leaps", 6, leaps);
	trial("ladder", 6, ladder);
	trial("no wall in front", 3, off_ladder);
	trial("flies", 5, flies);
	trial("passes walls", 4, passes);
	trial("stands still", 2, still);
	trial("dead", 4, dead);
	trial("jumps", 6, jumps);
};

float waited;

// FTE has no settings for a move until the level has settled, which takes two frames.
void() goes_on =
{
	waited++;
	if (waited < 4)
		return;
	if (!mode)
	{
		mode = 1;
		trial_of = 1;
		// FTE takes frames of 0.013 seconds for a player that they move. Ours here are of 0.1.
		cvar_set("sv_mintic", "0.1");
		cvar_set("sv_maxtic", "0.1");
		cvar_set("sv_nqplayerphysics", "1");
		bot = spawnclient();
		print("the frames move it\n");
		return;
	}
	trials();
	if (trial_of <= tried)
		return;
	trial_of = 1;
	mode++;
	if (mode == 2)
	{
		print("the frames move it, with steps in the air\n");
		cvar_set("pm_airstep", "1");
		cvar_set("sv_wallfriction", "0");
	}
	else
	{
		cvar_set("sv_nqplayerphysics", "auto");
		cvar_set("pm_airstep", "");
		cvar_set("sv_wallfriction", "1");
		test_frames = 0;
	}
};

void() test =
{
	test_frame = goes_on;
	test_frames = 1;
};
