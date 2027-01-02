// SPDX-License-Identifier: GPL-3.0-or-later
// What the console says of the sounds that a program starts and of the messages that it writes.

// Each builtin is found by its name (FTEBI-1.4).
void(vector pos, string samp, float vol, float atten) ambientsound = #0;
void(string name, string value) cvar_set = #0;
string(float) ftos = #0;
float(string soundname, optional float queryonly) getsoundindex = #0;
void(entity client, string s) ex_localsound = #0;
void(vector where, float set) multicast = #0;
void(vector origin, string sample, float volume, float attenuation) pointsound = #0;
string(string s) precache_sound = #0;
void(string text, ...) print = #0;
void(entity e, float chan, string samp, float vol, float atten, ...) sound = #0;
entity() spawn = #0;
void(entity ent, float channel) stopsound = #0;
void(float to, float val) WriteByte = #0;
void(float to, float val) WriteChar = #0;
void(float to, float val) WriteShort = #0;
void(float to, float val) WriteLong = #0;
void(float to, string val) WriteString = #0;

void(float n) line = { print(ftos(n), "\n"); };

void() started =
{
	entity e = spawn();
	e.classname = "thing";
	// spec FTEBI-23.1: a sound that is not in the list
	sound(e, 0, "misc/late.wav", 1, 1);
	line(getsoundindex("misc/late.wav", 1) > 0);
	sound(e, 0, "misc/late.wav", 1, 1);
	pointsound('0 0 0', "misc/late2.wav", 1, 1);
	// spec FTEBI-26.1: numbers that are wrong, with a developer's warning and without
	cvar_set("developer", "1");
	sound(e, 0, "misc/late.wav", 1, 4);
	sound(e, 0, "misc/late.wav", 1, -1);
	cvar_set("developer", "0");
	sound(e, 0, "misc/late.wav", 1, 4);
	sound(e, 0, "misc/late.wav", -1, 1);
	sound(e, 0, "misc/late.wav", 2, 1);
	sound(e, 256, "misc/late.wav", 1, 1);
	sound(e, -1, "misc/late.wav", 1, 1);
	pointsound('0 0 0', "misc/late.wav", -1, 1);
	pointsound('0 0 0', "misc/late.wav", 1, 9);
	sound(e, 0, "", 1, 1);
	// spec FTEBI-26.6: a sound that stops
	stopsound(e, 3);
	stopsound(e, 300);
	// spec FTEBI-26.7: a sound for one that is no player
	ex_localsound(e, "misc/late.wav");
	// spec FTEBI-26.8: a sound that is not in the list
	ambientsound('0 0 0', "misc/late.wav", 1, 1);
	ambientsound('0 0 0', "misc/none.wav", 1, 1);
	line(getsoundindex("misc/none.wav", 1));
};

void() written =
{
	// What FTE says while it translates a message for clients of another game is left out.
	cvar_set("dpcompat_nopreparse", "1");
	// spec FTEBI-24.11: a number that does not fit
	WriteByte(4, 255);
	WriteByte(4, -128);
	WriteByte(4, 256);
	WriteChar(4, 200);
	WriteShort(4, 70000);
	WriteLong(4, 70000);
	cvar_set("developer", "1");
	WriteByte(4, 256);
	WriteByte(4, -129);
	WriteChar(4, 200);
	WriteShort(4, 70000);
	cvar_set("developer", "0");
	// spec FTEBI-24.8: nowhere to write to
	WriteByte(1, 1);
	WriteString(1, "no one");
	// spec FTEBI-24.6: what was written goes, and then there is nothing to send
	multicast('0 0 0', 0);
	cvar_set("dpcompat_nopreparse", "0");
};

void() test =
{
	cvar_set("developer", "0");
	started();
	written();
	cvar_set("developer", "1");
};
