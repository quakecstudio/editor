// SPDX-License-Identifier: GPL-3.0-or-later
// The commands that a program gives the console, and those that the console asks it about.
void() executecommand = #0;
string(string text) readcmd = #0;
void(string s, ...) print = #0;
void(string s, ...) localcmd = #46;
float(string s) tokenize_console = #0;
string(float n) argv = #442;
string(float value) ftos = #26;
string(string name) cvar_string = #448;
string(entity e, string key) infokey = #0;
void(string name, optional string about) registercommand = #0;
entity() spawn = #14;

float asked;

float(string text) ConsoleCmd =
{
	float count = tokenize_console(text);
	asked = asked + 1;
	print("asked [", text, "] ", ftos(count));
	print(" ", argv(0), "\n");
	return argv(0) != "nobodys";
};

void(string text) run =
{
	localcmd(text, "\n");
	executecommand();
};

void(string text) shown =
{
	run(text);
	print(text, ": [", cvar_string("mine"), "]\n");
};

void() test =
{
	// spec FTEBI-39.3: the lines of `localcmd` are done at once
	// spec FTEBI-39.8: FTE's commands for settings
	shown("set mine 5");
	shown("inc mine");
	shown("inc mine -2.5");
	shown("inc mine 0.125");
	shown("toggle mine");
	shown("toggle mine");
	shown("toggle mine a b");
	shown("toggle mine a b");
	shown("set mine two words");
	shown("set mine two words // no comment");
	shown("set mine \"in quotes\" and not");
	shown("seta mine 7");
	shown("set mine \"set mine 9\"");
	shown("vstr mine");
	run("inc nothing_known");
	run("inc");
	run("toggle");
	run("set mine");
	run("setfl mine");
	run("vstr");

	// spec FTEBI-38.5: the program is asked about a line that the console does not know
	run("mine_only a \"b c\"");
	run("cl_warncmd 0");
	run("nobodys 1");
	run("cl_warncmd 1");
	run("nobodys 2");
	print("<", readcmd("nobodys 3\n"), ">\n");
	print(ftos(asked), "\n");

	// spec FTEBI-39.5: a command of the program's own
	registercommand("own_command");
	run("own_command 1 2");
	print(ftos(asked), "\n");

	// spec FTEBI-39.4: what a command prints
	print("<", readcmd("echo one two\n"), ">\n");

	// spec FTEBI-39.8, FTEBI-34.3: the server's own keys
	run("localinfo rules hard");
	print(infokey(world, "rules"), "\n");
	run("localinfo a");
	run("localinfo *a 1");
	run("serverinfo hat two words");
	print(infokey(world, "hat"), "\n");
	run("serverinfo hat");
	run("serverinfo *hat 1");

	// spec FTEBI-39.3: `self` and `other` are as they were
	entity e = spawn();
	self = e;
	run("mine_only");
	print(self == e ? "self\n" : "changed\n");
};
