// SPDX-License-Identifier: GPL-3.0-or-later
// Entities that the server moves (FTEBI-21). `newmis` moves the one that a case is about for 0.05
// seconds in each frame, whatever the clock says.
void(string text,...) print = #0;
string(vector) vtos = #0;
string(string s) precache_model = #0;
string(string s) precache_sound = #0;
string(float) ftos = #0;
string(string fmt, ...) sprintf = #0;
entity() spawn = #0;
void(entity) remove = #0;
void(entity ent, vector neworg) setorigin = #0;
void(entity e, vector min, vector max) setsize = #0;
entity(entity start, .string field, string match) find = #0;
void(string cvarname, string valuetoset) cvar_set = #0;
void(vector fwd) makevectors = #0;
void(entity tossent, entity ignore) tracetoss = #0;
float(entity pusher, vector move, vector amove) pushmove = #0;

const float SOLID_NOT = 0, SOLID_TRIGGER = 1, SOLID_BBOX = 2, SOLID_SLIDEBOX = 3, SOLID_BSP = 4;
const float SOLID_PORTAL = 21;
const float MOVETYPE_ANGLENOCLIP = 1, MOVETYPE_STEP = 4, MOVETYPE_FLY = 5, MOVETYPE_TOSS = 6;
const float MOVETYPE_PUSH = 7, MOVETYPE_NOCLIP = 8, MOVETYPE_FLYMISSILE = 9, MOVETYPE_BOUNCE = 10;
const float MOVETYPE_BOUNCEMISSILE = 11, MOVETYPE_FOLLOW = 12, MOVETYPE_PUSHPULL = 13;
const float MOVETYPE_SWIM = 14, MOVETYPE_FLY_WORLDONLY = 33;
const float FL_FLY = 1, FL_SWIM = 2, FL_MONSTER = 32, FL_ONGROUND = 512, FL_MOVECHAIN_ANGLE = 32768;

entity newmis;
.float count, gravity, bouncefactor, bouncestop, skin, impulse;
.vector gravitydir, punchangle;
.void() customphysics, chainmoved;
.entity movechain, aiment;
.void(float was, float now) contentstransition;
.vector(vector from, vector facing) camera_transform;

entity mover, other_one, wall;
float case_number, steps, waits;
string case_name;

// A level that goes on after it has settled needs the player's model.
void() worldspawn =
{
	precache_model("progs/player.mdl");
	precache_sound("misc/h2ohit1.wav");
	precache_sound("demon/dland2.wav");
};

string(entity e) who =
{
	if (e == world) return "world";
	if (e == wall) return "wall";
	if (e == mover) return "mover";
	if (e == other_one) return "other one";
	return "another";
};

void(string s, entity e) told =
{
	print(s, sprintf(" at %.4v speed %.4v", e.origin, e.velocity), sprintf(" faces %.4v ", e.angles));
	print(e.flags & FL_ONGROUND ? "on " : "off ", who(e.groundentity), " ");
	print(ftos(e.watertype), " ", ftos(e.waterlevel));
	if (e.gravitydir)
		print(sprintf(" falls %.4v", e.gravitydir));
	print("\n");
};

entity(vector at, float kind, float solidity, vector low, vector high) thing =
{
	local entity e = spawn();
	e.movetype = kind;
	e.solid = solidity;
	setsize(e, low, high);
	setorigin(e, at);
	return e;
};

entity(vector at, float kind) ball = { return thing(at, kind, SOLID_BBOX, '-4 -4 -4', '4 4 4'); };

void() touched =
{
	print("  ", who(self), " touched by ", who(other), " ", sprintf("%.4f %.4v", trace_fraction, trace_plane_normal));
	print(" ", who(trace_ent), "\n");
};

void() entered = { print("  ", who(self), " entered by ", who(other), "\n"); };

void(float was, float now) changed = { print("  contents ", ftos(was), " ", ftos(now), " ", who(self), "\n"); };

void() thought = { print("  thinks ", who(self), "\n"); };

void() thinks_again =
{
	print("  thinks ", who(self), "\n");
	self.count = self.count + 1;
	if (self.count < 4)
		self.nextthink = time + (self.count == 3 ? 0 : 0.01);
};

void() own_physics =
{
	print("  own physics ", who(self), "\n");
	setorigin(self, self.origin + '1 2 3');
};

void() carried = { print("  chain moved ", who(self), " ", vtos(self.origin), " ", vtos(self.angles), "\n"); };

vector(vector from, vector facing) through =
{
	print("  through ", who(self), sprintf(" %.3v %.3v", from, facing), "\n");
	print(sprintf("  axes %.3v %.3v %.3v", v_forward, v_right, v_up), "\n");
	v_forward = [0 - v_forward_y, v_forward_x, v_forward_z];
	v_right = [0 - v_right_y, v_right_x, v_right_z];
	v_up = [0 - v_up_y, v_up_x, v_up_z];
	return [300, 100, from_z];
};

// Goes the same way in each frame, into whatever it is at.
void() pushes_on =
{
	self.velocity = self.count ? '300 -200 0' : '300 200 0';
	self.nextthink = time + 0.001;
};

void() climbs =
{
	self.velocity = '-300 20 -100';
	self.nextthink = time + 0.001;
};

void() stopped = { print("  blocked ", who(self), " by ", who(other), "\n"); };

void() jumps =
{
	print("  jumps\n");
	setorigin(self, self.origin + '0 0 8');
	self.angles = self.angles + '0 10 0';
};

void() lifts = { setorigin(self, self.origin + '0 0 8'); };

void() turns = { self.angles = self.angles + '0 10 0'; };

// A portal in the wall at the end of the room, which looks along x.
entity() portal_on_the_wall =
{
	local entity e = thing('511 100 60', 0, SOLID_PORTAL, '-4 -64 -64', '4 64 64');
	e.angles = '0 180 0';
	e.impulse = 160;
	e.camera_transform = through;
	return e;
};

// Sets the next case up in `mover`, and says how many frames it has. It gives 0 after the last.
float() next_case =
{
	local entity e;
	switch (case_number)
	{
	case 1:
		// spec FTEBI-21.26: what is thrown falls and lands
		case_name = "toss";
		mover = ball('100 100 60', MOVETYPE_TOSS);
		mover.velocity = '60 20 0';
		mover.avelocity = '10 20 30';
		mover.touch = touched;
		return 9;
	case 2:
		// spec FTEBI-21.26: what bounces loses half its speed
		case_name = "bounce";
		mover = ball('100 100 60', MOVETYPE_BOUNCE);
		mover.velocity = '200 20 0';
		return 21;
	case 3:
		// spec FTEBI-21.26: or keeps the share that it says
		case_name = "bouncefactor";
		mover = ball('100 100 60', MOVETYPE_BOUNCE);
		mover.velocity = '200 20 0';
		mover.bouncefactor = 0.8;
		mover.bouncestop = 0.2;
		return 29;
	case 4:
		// spec FTEBI-21.26: it does not fall for a `movetype` of 11
		case_name = "bouncemissile";
		mover = ball('480 100 60', MOVETYPE_BOUNCEMISSILE);
		mover.velocity = '400 20 0';
		return 4;
	case 5:
		// spec PRULE-2.4: each falls its own way and by its own share
		case_name = "gravitydir";
		mover = ball('400 100 60', MOVETYPE_TOSS);
		mover.gravitydir = '1 0 0';
		mover.gravity = 0.5;
		mover.velocity = '0 10 0';
		return 14;
	case 6:
		// spec FTEBI-21.23: the two touch each other
		case_name = "missile";
		other_one = ball('200 100 60', MOVETYPE_FLY);
		other_one.touch = touched;
		mover = ball('100 100 60', MOVETYPE_FLYMISSILE);
		mover.touch = touched;
		mover.velocity = '1000 0 0';
		return 3;
	case 7:
		// spec FTEBI-21.25: into a liquid, with the function that tells of it
		case_name = "water";
		mover = ball('64 450 60', MOVETYPE_TOSS);
		mover.contentstransition = changed;
		mover.watertype = -1;
		return 8;
	case 8:
		// spec FTEBI-21.25: and without it
		case_name = "splash";
		mover = ball('64 450 60', MOVETYPE_TOSS);
		mover.watertype = -1;
		return 8;
	case 9:
		// spec FTEBI-21.27: what stands falls, then thinks
		case_name = "step";
		mover = thing('100 100 60', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '40 0 0';
		mover.think = thought;
		mover.nextthink = time + 0.01;
		return 8;
	case 10:
		// spec FTEBI-21.22: it slides along what it meets
		case_name = "slide";
		mover = thing('490 490 130', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '300 200 0';
		return 8;
	case 11:
		// spec PRULE-2.5: it leaves the ground when it goes up
		case_name = "rises";
		mover = thing('100 100 24', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.flags = FL_ONGROUND;
		mover.velocity = '0 0 100';
		return 7;
	case 12:
		// spec PRULE-2.12: a swimmer falls out of water
		case_name = "swimmer";
		mover = thing('64 450 100', MOVETYPE_STEP, SOLID_SLIDEBOX, '-8 -8 -8', '8 8 8');
		mover.flags = FL_SWIM;
		return 3;
	case 13:
		// spec FTEBI-21.17: 8 and 1 go through everything
		case_name = "noclip";
		mover = ball('500 100 60', MOVETYPE_NOCLIP);
		mover.velocity = '200 10 0.1';
		mover.avelocity = '100 7 0.3';
		return 3;
	case 14:
		case_name = "anglenoclip";
		mover = ball('500 100 60', MOVETYPE_ANGLENOCLIP);
		mover.velocity = '200 10 0.1';
		return 2;
	case 15:
		// spec FTEBI-21.17: and 33 past all but the map
		case_name = "worldonly";
		other_one = ball('200 100 60', MOVETYPE_FLY);
		mover = ball('100 100 60', MOVETYPE_FLY_WORLDONLY);
		mover.velocity = '1600 0 0';
		return 2;
	case 16:
		// spec FTEBI-21.17: what the engine does not know stays
		case_name = "unknown";
		mover = ball('100 100 60', 77);
		mover.velocity = '1600 0 0';
		return 1;
	case 17:
		// spec FTEBI-21.18
		case_name = "customphysics";
		mover = ball('100 100 60', MOVETYPE_TOSS);
		mover.customphysics = own_physics;
		return 2;
	case 18:
		// spec FTEBI-21.20: it thinks again in the frame, until a think sets one that is not later
		case_name = "thinks";
		mover = ball('100 100 60', MOVETYPE_FLY);
		mover.think = thinks_again;
		mover.nextthink = time + 0.01;
		return 1;
	case 19:
		case_name = "thinks once";
		cvar_set("sv_gameplayfix_multiplethinks", "0");
		mover = ball('100 100 60', MOVETYPE_FLY);
		mover.velocity = '100 0 0';
		mover.nextthink = 0;
		// spec FTEBI-21.65: `newmis` does nothing then. It would move by 5.
		mover.movetype = 0;
		mover.customphysics = own_physics;
		return 1;
	case 20:
		// spec FTEBI-21.24: it turns with what it is on
		cvar_set("sv_gameplayfix_multiplethinks", "1");
		case_name = "follow";
		other_one = ball('200 100 60', 0);
		other_one.angles = '10 50 0';
		mover = ball('100 100 60', MOVETYPE_FOLLOW);
		mover.aiment = other_one;
		mover.view_ofs = '10 20 30';
		mover.punchangle = '0 20 0';
		mover.v_angle = '1 2 3';
		return 1;
	case 21:
		case_name = "follow as joined";
		other_one = ball('200 100 60', 0);
		mover = ball('100 100 60', MOVETYPE_FOLLOW);
		mover.aiment = other_one;
		mover.view_ofs = '10 20 30';
		return 1;
	case 22:
		// spec FTEBI-21.23: it does not leave the water
		case_name = "swims";
		mover = ball('64 450 30', MOVETYPE_SWIM);
		mover.velocity = '0 0 200';
		return 4;
	case 23:
		// spec FTEBI-21.28
		case_name = "chain";
		other_one = ball('200 100 60', 0);
		other_one.flags = FL_MOVECHAIN_ANGLE;
		other_one.chainmoved = carried;
		e = ball('200 200 60', 0);
		e.chainmoved = carried;
		other_one.movechain = e;
		mover = ball('100 100 60', MOVETYPE_FLY);
		mover.velocity = '100 0 0';
		mover.avelocity = '0 100 0';
		mover.movechain = other_one;
		return 2;
	case 24:
		// spec FTEBI-21.21: it comes out where the portal says
		case_name = "portal";
		other_one = portal_on_the_wall();
		mover = thing('480 100 60', MOVETYPE_FLY, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '800 40 0';
		mover.angles = '10 20 0';
		return 3;
	case 25:
		case_name = "portal slide";
		other_one = portal_on_the_wall();
		mover = thing('480 100 60', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.flags = FL_MONSTER;
		mover.velocity = '800 40 0';
		mover.angles = '10 20 0';
		return 3;
	case 26:
		// spec FTEBI-21.30, FTEBI-21.31: a door goes to its think, and takes what is in its way
		case_name = "push";
		mover = wall;
		wall.ltime = 0;
		wall.nextthink = 0.08;
		wall.think = thought;
		wall.velocity = '100 0 0';
		other_one = ball('293 288 64', MOVETYPE_FLY);
		return 3;
	case 27:
		// spec FTEBI-21.30: what its think does is a push
		case_name = "think push";
		mover = wall;
		wall.ltime = 0;
		wall.nextthink = 0.02;
		wall.think = jumps;
		wall.velocity = '0 0 0';
		other_one = ball('272 288 100', MOVETYPE_FLY);
		other_one.flags = FL_ONGROUND;
		other_one.groundentity = wall;
		return 2;
	case 48:
	case 49:
		// spec FTEBI-21.30: and so when it only moves, or only turns
		case_name = "think push one way";
		mover = wall;
		setorigin(wall, '0 0 0');
		wall.angles = '0 10 0';
		wall.ltime = 0;
		wall.nextthink = 0.02;
		wall.think = case_number == 48 ? lifts : turns;
		wall.movetype = MOVETYPE_PUSH;
		wall.velocity = '0 0 0';
		other_one = ball('272 288 100', MOVETYPE_FLY);
		other_one.flags = FL_ONGROUND;
		other_one.groundentity = wall;
		return 2;
	case 28:
		// spec FTEBI-21.31: what cannot go stops it, and its clock with it
		case_name = "blocked";
		setorigin(wall, '185 0 0');
		mover = wall;
		wall.angles = '0 0 0';
		wall.ltime = 0;
		wall.nextthink = 1;
		wall.think = thought;
		wall.blocked = stopped;
		wall.velocity = '300 0 0';
		other_one = thing('494 288 64', MOVETYPE_FLY, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		return 2;
	case 29:
		// spec FTEBI-21.17: 13 pushes too
		case_name = "pushpull";
		setorigin(wall, '0 0 0');
		mover = wall;
		wall.movetype = MOVETYPE_PUSHPULL;
		wall.ltime = 0;
		wall.nextthink = 1;
		wall.velocity = '100 0 0';
		wall.avelocity = '0 20 0';
		other_one = ball('293 288 64', MOVETYPE_FLY);
		return 1;
	case 30:
		// spec FTEBI-21.19: a speed is brought down along its line
		case_name = "fast";
		cvar_set("sv_maxvelocity", "500");
		cvar_set("sv_nqplayerphysics", "0");
		mover = ball('100 100 60', MOVETYPE_FLY);
		mover.velocity = '600 800 0';
		return 1;
	case 31:
		// spec FTEBI-21.19: or each part by itself, where the frames move the players
		case_name = "fast parts";
		cvar_set("sv_nqplayerphysics", "1");
		mover = ball('100 100 60', MOVETYPE_FLY);
		mover.velocity = '600 800 0';
		return 1;
	case 32:
		case_name = "fast parts back";
		wall.nextthink = 0;
		wall.avelocity = wall.velocity = '0 0 0';
		wall.angles = '0 0 0';
		setorigin(wall, '0 0 0');
		mover = ball('400 400 60', MOVETYPE_FLY);
		mover.velocity = '-600 -800 0';
		return 1;
	case 50:
		// spec PRULE-2.29: a place is rounded once, and not for each part of the sum
		case_name = "precise";
		mover = ball('83.59 100.21 60.1', MOVETYPE_NOCLIP);
		mover.velocity = '777.95 362.19 7.77';
		return 5;
	case 51:
	case 52:
		// spec PRULE-2.5: it leaves the ground at a 32nd of a unit in a second
		case_name = "leaves";
		mover = ball('100 100 4.03125', MOVETYPE_TOSS);
		mover.flags = FL_ONGROUND;
		mover.velocity = case_number == 51 ? '0 0 0.5' : '0 0 0.01';
		return 1;
	case 53:
		// spec FTEBI-21.26: at a speed of 60 it bounces on
		case_name = "bounces at 60";
		mover = ball('100 100 8', MOVETYPE_BOUNCE);
		mover.velocity = '0 0 -80';
		return 2;
	case 54:
		// spec FTEBI-21.21: the setting says which way a pitch goes
		case_name = "portal pitch";
		cvar_set("r_meshpitch", "1");
		other_one = portal_on_the_wall();
		mover = thing('480 100 60', MOVETYPE_FLY, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '800 40 0';
		mover.angles = '10 20 0';
		return 3;
	case 55:
		// spec PRULE-2.11: down a slope and up it
		case_name = "askew";
		cvar_set("r_meshpitch", "-1");
		wall.movetype = MOVETYPE_PUSH;
		wall.angles = '30 0 0';
		setorigin(wall, '100 0 150');
		mover = thing('425 288 130', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '-300 20 0';
		mover.think = climbs;
		mover.nextthink = time + 0.01;
		mover.touch = touched;
		return 4;
	case 33:
		// spec FTEBI-21.21: it goes on to what is behind the portal
		case_name = "portal hit";
		cvar_set("sv_nqplayerphysics", "0");
		cvar_set("sv_maxvelocity", "10000");
		other_one = portal_on_the_wall();
		mover = thing('480 100 60', MOVETYPE_FLY, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '4000 40 0';
		mover.touch = touched;
		return 2;
	case 34:
		// spec FTEBI-21.22: and slides along it
		case_name = "portal slide on";
		other_one = portal_on_the_wall();
		mover = thing('480 100 60', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '4000 900 0';
		mover.touch = touched;
		return 2;
	case 35:
	case 36:
	case 37:
		// spec FTEBI-21.26: what does not move touches what it is in when it is solid and is to think
		case_name = "still";
		other_one = thing('100 100 60', 0, SOLID_TRIGGER, '-16 -16 -16', '16 16 16');
		other_one.touch = entered;
		mover = ball('100 100 60', MOVETYPE_FLY);
		if (case_number == 36)
			mover.solid = SOLID_NOT;
		if (case_number != 37)
			mover.nextthink = time + 1000;
		return 2;
	case 38:
		// spec FTEBI-21.26: the setting holds what is in something else
		case_name = "trapped";
		cvar_set("sv_gameplayfix_trappedwithin", "1");
		mover = ball('272 288 64', MOVETYPE_TOSS);
		mover.velocity = '20 0 0';
		return 2;
	case 39:
		case_name = "a trigger trapped";
		mover = thing('272 288 64', MOVETYPE_TOSS, SOLID_TRIGGER, '-4 -4 -4', '4 4 4');
		mover.velocity = '20 0 0';
		return 2;
	case 40:
		case_name = "not trapped";
		mover = ball('100 100 60', MOVETYPE_TOSS);
		mover.velocity = '20 0 0';
		return 2;
	case 41:
		// spec FTEBI-21.26: its own share of the gravity says how slowly it lands
		case_name = "bouncestop";
		cvar_set("sv_gameplayfix_trappedwithin", "0");
		mover = ball('100 100 24', MOVETYPE_BOUNCE);
		mover.gravity = 0.5;
		mover.bouncefactor = 0.8;
		mover.bouncestop = 0.2;
		return 30;
	case 42:
	case 43:
		// spec FTEBI-21.26: the setting takes the speed off the slope and not off the floor
		case_name = "slope";
		cvar_set("sv_gameplayfix_grenadebouncedownslopes", case_number == 42 ? "0" : "1");
		wall.angles = '30 0 0';
		setorigin(wall, '100 0 150');
		mover = ball('383 288 130', MOVETYPE_BOUNCE);
		mover.velocity = '0 0 -200';
		return 8;
	case 44:
	case 45:
		// spec FTEBI-21.22: the setting keeps what stands on something from touching it again
		case_name = "touches again";
		cvar_set("dpcompat_noretouchground", case_number == 44 ? "0" : "1");
		wall.angles = '0 0 0';
		setorigin(wall, '0 0 0');
		mover = thing('486 100 26', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '400 0 -100';
		mover.touch = touched;
		return 3;
	case 46:
		// spec FTEBI-21.22: but it does touch another thing
		case_name = "touches another";
		mover = thing('230 288 40', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		other_one = thing('256 288 0', 0, SOLID_BBOX, '0 -32 0', '16 32 60');
		setorigin(wall, '0 0 -200');
		mover.velocity = '400 0 -700';
		mover.touch = touched;
		return 3;
	case 47:
		// spec PRULE-2.11: two walls at once
		case_name = "corner";
		cvar_set("dpcompat_noretouchground", "0");
		setorigin(wall, '0 0 0');
		mover = thing('495.5 495 130', MOVETYPE_STEP, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
		mover.velocity = '300 200 0';
		mover.think = pushes_on;
		mover.nextthink = time + 0.01;
		mover.touch = touched;
		return 6;
	}
	return 0;
};

// What an entity that is pushed and the one that pushes it become.
void(vector step, vector turn) pushed =
{
	print(ftos(pushmove(wall, step, turn)), "\n");
	told(" wall", wall);
	told(" other", other_one);
	setorigin(wall, '0 0 0');
	wall.angles = '0 0 0';
};

// Pushes what stands by the wall at the end of the room into that wall.
void(vector turn) squeezed =
{
	setorigin(wall, '191 0 0');
	setorigin(other_one, '495.9 288 64');
	other_one.angles = '0 0 0';
	pushed('20 0 0', turn);
};

// What may be in the way of the wall, which turns by `turn`.
void(vector turn) squeezes =
{
	// spec FTEBI-21.31: what cannot go stops it
	setsize(other_one, '-16 -16 -24', '16 16 32');
	squeezed(turn);
	// spec FTEBI-21.33: but not what has no width, or is not solid, or when its skin is below 0
	setsize(other_one, '0 0 0', '0 0 0');
	squeezed(turn);
	setsize(other_one, '-16 -16 -24', '16 16 32');
	other_one.solid = SOLID_NOT;
	squeezed(turn);
	other_one.solid = SOLID_TRIGGER;
	squeezed(turn);
	print(vtos(other_one.mins), " ", vtos(other_one.maxs), "\n");
	setsize(other_one, '-16 -16 -24', '16 16 32');
	other_one.solid = SOLID_SLIDEBOX; wall.skin = -3;
	squeezed(turn);
	setsize(other_one, '0 0 0', '0 0 0');
	squeezed(turn);
	setsize(other_one, '-16 -16 -24', '16 16 32');
	other_one.solid = SOLID_NOT;
	squeezed(turn);
	print(vtos(other_one.mins), " ", vtos(other_one.maxs), "\n");
	// and what is stuck in something else keeps its size
	setorigin(wall, '191 0 0');
	setorigin(other_one, '500 288 64');
	pushed('20 0 0', turn);
	print(vtos(other_one.mins), " ", vtos(other_one.maxs), "\n");
	other_one.solid = SOLID_SLIDEBOX;
	setorigin(wall, '191 0 0');
	setorigin(other_one, '500 288 64');
	pushed('20 0 0', turn);
	wall.skin = 0;
};

// Pushes what stands at `at` from where the wall is at `from`.
void(vector from, vector at, vector step, vector turn) nudged =
{
	setorigin(wall, from);
	setorigin(other_one, at);
	other_one.angles = '0 0 0';
	pushed(step, turn);
};

void() nudges =
{
	print("== nudges\n");
	other_one = thing('100 100 60', MOVETYPE_FLY, SOLID_SLIDEBOX, '-16 -16 -24', '16 16 32');
	// spec FTEBI-21.31: what was a little in the wall is taken an eighth further, and comes free
	nudged('0 0 0', '303.9 288 64', '8 0 0', '0 0 0');
	nudged('0 0 0', '303.8 288 64', '8 0 0', '0 0 0');
	nudged('0 0 0', '272 335.9 64', '0 3 0', '0 0 0');
	nudged('0 0 0', '272 240.1 64', '0 -3 0', '0 0 0');
	nudged('0 0 0', '303.95 335.95 64', '3 4 0', '0 0 0');
	// spec FTEBI-21.32: and one that turns tries an eighth each way
	nudged('192 0 0', '496 335.95 64', '0.1 0 0', '0 0.001 0');
	nudged('192 0 0', '496 240.05 64', '0.1 0 0', '0 0.001 0');
	nudged('192 0 0', '496 288 119.95', '0.1 0 0', '0 0.001 0');
	nudged('192 0 40', '496 288 40.05', '0.1 0 0', '0 0.001 0');
	nudged('192 0 0', '496 335.7 64', '0.1 0 0', '0 0.001 0');
	// spec FTEBI-21.31: what it takes from the floor is no longer on it
	setorigin(wall, '0 0 -20');
	setorigin(other_one, '305 288 24');
	other_one.flags = FL_ONGROUND; other_one.groundentity = world;
	pushed('8 0 0', '0 0 0');
	// spec FTEBI-21.33: and contents take along what is in them already
	wall.skin = -3;
	nudged('0 0 0', '300 288 64', '8 0 0', '0 0 0');
	wall.skin = 0;
	// spec FTEBI-21.32: it meets what it turns into where it goes, and not where it was
	setorigin(wall, '-200 0 0');
	setorigin(other_one, '290.8 318 64');
	pushed('200 20 0', '0 2 0');
	setorigin(wall, '200 0 0');
	setorigin(other_one, '290.8 318 64');
	pushed('-200 20 0', '0 2 0');
	setorigin(wall, '-200 0 0');
	setorigin(other_one, '80 288 64');
	pushed('200 20 0', '0 2 0');
	// spec FTEBI-21.32: one that is no pusher takes only what is on it
	wall.movetype = MOVETYPE_NOCLIP;
	setorigin(other_one, '303 288 64');
	other_one.flags = 0; other_one.groundentity = world;
	pushed('8 0 0', '0 2 0');
	setorigin(other_one, '272 288 120.5');
	other_one.flags = FL_ONGROUND; other_one.groundentity = wall;
	pushed('8 0 0', '0 2 0');
	wall.movetype = MOVETYPE_PUSHPULL;
	pushed('8 0 0', '0 2 0');
	wall.movetype = MOVETYPE_PUSH;
	remove(other_one);
	other_one = world;
};

void() pushes =
{
	print("== pushmove\n");
	wall.movetype = MOVETYPE_PUSH;
	wall.blocked = stopped;
	wall.avelocity = wall.velocity = '0 0 0';
	setorigin(wall, '0 0 0');
	wall.angles = '0 0 0';
	// spec FTEBI-21.64, FTEBI-21.31: along, and with what it goes into
	other_one = ball('293 288 64', MOVETYPE_FLY);
	pushed('8 0 0', '0 0 0');
	// spec FTEBI-21.32: round, with what it is to take
	setorigin(other_one, '293 310 64');
	pushed('0 0 0', '0 5 0');
	setorigin(other_one, '272 288 100');
	other_one.flags = FL_ONGROUND; other_one.groundentity = wall;
	pushed('0 0 4', '0 30 0');
	setorigin(other_one, '272 288 100');
	other_one.flags = FL_ONGROUND; other_one.groundentity = wall;
	pushed('0 0 0', '20 0 0');
	// spec FTEBI-21.31: it is left where it is when it is free there
	setorigin(other_one, '272 288 100');
	other_one.flags = FL_ONGROUND; other_one.groundentity = wall;
	pushed('400 0 0', '0 0 0');
	squeezes('0 0 0'); squeezes('0 0.5 0');
	setsize(other_one, '-4 -4 -4', '4 4 4'); other_one.solid = SOLID_BBOX;
	setorigin(wall, '0 0 0');
	// spec FTEBI-21.32: those that moved touch the triggers they are in
	setorigin(other_one, '293 310 64');
	mover = thing('293 310 64', 0, SOLID_TRIGGER, '-16 -16 -16', '16 16 16');
	mover.touch = touched;
	pushed('0 0 0', '0 5 0');
	remove(mover);
	remove(other_one);
	nudges();
};

void(entity ignored) thrown =
{
	tracetoss(mover, ignored);
	print(sprintf("%.4f %.4v %.4v ", trace_fraction, trace_endpos, trace_plane_normal), who(trace_ent), " ");
	print(sprintf("%.4v %.4v", mover.origin, mover.velocity), "\n");
};

void() tosses =
{
	print("== tracetoss\n");
	// spec FTEBI-21.29
	mover = ball('100 100 60', MOVETYPE_TOSS);
	mover.velocity = '200 20 100';
	thrown(world);
	mover.gravity = 0.5; mover.gravitydir = '1 0 0';
	thrown(world);
	other_one = ball('200 110 60', MOVETYPE_FLY);
	mover.gravity = 0;
	thrown(world); thrown(other_one);
	mover.velocity = '0 0 9000';
	thrown(world);
	// it is held by what it hits, and falls on past what it is to ignore
	mover.velocity = '200 20 200';
	thrown(world); thrown(other_one);
	mover.velocity = '0 0 900';
	thrown(world);
	setorigin(other_one, '100 100 150');
	thrown(world); thrown(other_one);
	remove(mover); remove(other_one);
};

void() goes_on =
{
	if (waits)
	{
		// What FTE reads once for a level is there after its first frames.
		waits = waits - 1;
		return;
	}
	if (steps)
	{
		steps = steps - 1;
		told(case_name, mover);
		if (case_number == 50)
			print(sprintf("  at %.9g %.9g %.9g\n", mover.origin_x, mover.origin_y, mover.origin_z));
		if (other_one)
			told(" other", other_one);
	}
	if (!steps)
	{
		if (mover != wall)
			remove(mover);
		if (other_one)
			remove(other_one);
		other_one = world;
		case_number = case_number + 1;
		steps = next_case();
		if (!steps)
		{
			test_frames = 0;
			cvar_set("sv_nqplayerphysics", "auto");
			cvar_set("sv_maxvelocity", "10000");
			return;
		}
		print("== ", case_name, "\n");
	}
	newmis = mover;
};

void() test =
{
	wall = find(world, targetname, "wall");
	mover = wall;
	tosses();
	pushes();
	mover = wall;
	waits = 3;
	test_frame = goes_on;
	test_frames = 1;
};
