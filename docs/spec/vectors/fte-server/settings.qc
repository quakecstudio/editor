// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that read and set settings.
void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };

void() test =
{
	print("settings\n");
	// spec FTEBI-2.1: the engine's have FTE's first values
	quoted(cvar_string("pr_autocreatecvars")); line(cvar("pr_droptofloorunits")); quoted(cvar_defstring("pr_tempstringsize"));
	quoted(cvar_string("com_parseutf8")); line(cvar("sv_gravity")); line(cvar("sv_maxspeed")); line(cvar("sv_friction"));
	// spec FTEBI-8.1: the first use of a name makes a setting
	line(cvar_type("my_new")); line(cvar("my_new")); line(cvar_type("my_new")); quoted(cvar_description("my_new"));
	line(cvar("sv_maxairspeed")); line(cvar("sv_jumpvelocity"));
	line(cvar("bad name")); quoted(cvar_string("bad;name")); line(cvar(""));
	// spec FTEBI-8.2: the letters of a name in any case
	cvar_set("My_New", "12.5 rest"); line(cvar("my_new")); quoted(cvar_string("MY_NEW")); quoted(cvar_defstring("my_new"));
	cvar_setf("my_new", 1.5); quoted(cvar_string("my_new")); cvar_setf("my_new", 100); quoted(cvar_string("my_new"));
	cvar_setf("my_new", -0.000001); quoted(cvar_string("my_new")); cvar_setf("my_new", 0.1); quoted(cvar_string("my_new"));
	cvar_setf("my_new", 0); quoted(cvar_string("my_new"));
	// spec FTEBI-8.3: the value counts only with the flags
	line(registercvar("mine", "5")); quoted(cvar_string("mine"));
	line(registercvar("mine2", "5", 0)); quoted(cvar_string("mine2")); line(registercvar("MINE2", "6", 0)); quoted(cvar_string("mine2"));
	line(registercvar("odd", "5", 1)); line(registercvar("odd name", "5", 0));
	line(registercvar("saved", "5", 32)); line(registercvar("hidden", "5", 2048));
	quoted(cvar_description("mine"));
	// spec FTEBI-8.4: what a setting is
	line(cvar_type("mine")); line(cvar_type("saved")); line(cvar_type("hidden")); line(cvar_type("no_such"));
	quoted(cvar_string("hidden")); line(cvar("hidden"));
	// spec FTEBI-8.5: these ask for a builtin's number
	line(cvar("pr_checkextension")); line(cvar("pr_builtin_find")); line(cvar("pr_map_builtin"));
	line(cvar("halflifebsp"));
	// spec FTEBI-8.6: some of the engine's are not for programs
	string before = cvar_string("log_name");
	cvar_set("log_name", "changed"); line(cvar_string("log_name") == before); line((cvar_type("Log_Name") & 4) != 0);
	cvar_set("addon15", "changed"); quoted(cvar_string("addon15")); line((cvar_type("addon15") & 4) != 0);
	cvar_set("rcon_password", "5"); quoted(cvar_string("rcon_password")); line(cvar("rcon_password"));
	line((cvar_type("rcon_password") & 4) != 0);
};
