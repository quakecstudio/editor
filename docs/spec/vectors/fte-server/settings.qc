// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that read and set settings (FTEBI-8).
// Each builtin is found by its name (FTEBI-1.4).
float(string name) cvar = #0;
string(string name) cvar_defstring = #0;
string(string cvarname) cvar_description = #0;
void(string name, string value) cvar_set = #0;
void(string cvar, float val) cvar_setf = #0;
string(string name) cvar_string = #0;
float(string name) cvar_type = #0;
string(float) ftos = #0;
void(string text,...) print = #0;
float(string name, string value, optional float flags) registercvar = #0;

// The bits of `cvar_type` but 16, for a setting that FTE describes.
const float WITHOUT_TEXT = 47;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };

void() test =
{
	cvar_set("developer", "0");
	print("settings\n");
	// FTEBI-2.1: the engine's have FTE's first values
	quoted(cvar_string("pr_autocreatecvars")); line(cvar("pr_droptofloorunits")); quoted(cvar_defstring("pr_tempstringsize"));
	quoted(cvar_string("com_parseutf8")); line(cvar("sv_gravity")); line(cvar("sv_maxspeed")); line(cvar("sv_friction"));
	// FTEBI-8.1: the first use of a name makes a setting
	line(cvar_type("my_new")); line(cvar("my_new")); line(cvar_type("my_new")); quoted(cvar_description("my_new"));
	line(cvar("sv_maxairspeed")); line(cvar("sv_jumpvelocity"));
	line(cvar("bad name")); quoted(cvar_string("bad;name")); line(cvar(""));
	// FTEBI-8.2: the letters of a name in any case
	cvar_set("My_New", "12.5 rest"); line(cvar("my_new")); quoted(cvar_string("MY_NEW")); quoted(cvar_defstring("my_new"));
	cvar_setf("my_new", 1.5); quoted(cvar_string("my_new")); cvar_setf("my_new", 100); quoted(cvar_string("my_new"));
	cvar_setf("my_new", -0.000001); quoted(cvar_string("my_new")); cvar_setf("my_new", 0.1); quoted(cvar_string("my_new"));
	cvar_setf("my_new", 0); quoted(cvar_string("my_new"));
	// FTEBI-8.3: the value counts only with the flags
	line(registercvar("mine", "5")); quoted(cvar_string("mine"));
	line(registercvar("mine2", "5", 0)); quoted(cvar_string("mine2")); line(registercvar("MINE2", "6", 0)); quoted(cvar_string("mine2"));
	line(registercvar("odd", "5", 1)); line(registercvar("odd name", "5", 0));
	line(registercvar("saved", "5", 32)); line(registercvar("hidden", "5", 2048));
	line(registercvar("cheat", "5", 16)); line(registercvar("served", "5", 256)); line(registercvar("own", "5", 512)); line(registercvar("none", "5", 4));
	quoted(cvar_description("mine"));
	// FTEBI-8.4: what a setting is
	line(cvar_type("cheat")); line(cvar_type("served")); line(cvar_type("own")); line(cvar_type("none"));
	line(cvar_type("mine")); line(cvar_type("saved")); line(cvar_type("hidden")); line(cvar_type("no_such"));
	quoted(cvar_string("hidden")); line(cvar("hidden"));
	// FTEBI-8.5: these ask for a builtin's number
	line(cvar("pr_checkextension")); line(cvar("pr_builtin_find")); line(cvar("pr_map_builtin"));
	line(cvar("halflifebsp"));
	// but not when a setting of the name is 0
	cvar_set("pr_checkextension", "0"); line(cvar("pr_checkextension")); cvar_set("pr_checkextension", "1"); line(cvar("pr_checkextension"));
	// FTEBI-8.6: some of the engine's are not for programs
	string before = cvar_string("log_name");
	cvar_set("log_name", "changed"); line(cvar_string("log_name") == before); line((cvar_type("Log_Name") & 4) != 0);
	cvar_set("addon15", "changed"); quoted(cvar_string("addon15")); line((cvar_type("addon15") & 4) != 0);
	cvar_set("rcon_password", "5"); quoted(cvar_string("rcon_password")); line(cvar("rcon_password"));
	line((cvar_type("rcon_password") & 4) != 0);
	// FTEBI-8.7: nothing sets some of them
	cvar_set("pr_tempstringsize", "5"); quoted(cvar_string("pr_tempstringsize")); line(cvar_type("pr_tempstringsize") & WITHOUT_TEXT);
	cvar_setf("PR_TempStringSize", 5); quoted(cvar_string("pr_tempstringsize"));
	// FTEBI-2.8: a second name is the same setting
	cvar_set("sv_stepheight", "20"); quoted(cvar_string("pm_stepheight")); line(cvar_type("SV_StepHeight") & WITHOUT_TEXT);
	cvar_set("developer", "1");
};
