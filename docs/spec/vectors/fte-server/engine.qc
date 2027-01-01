// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that ask the engine for the time and run functions by name (FTEBI-14).
// Each builtin is found by its name (FTEBI-1.4).
void() breakpoint = #0;
void(.../*, string funcname*/) callfunction = #0;
void() calltimeofday = #0;
void(string name, string value) cvar_set = #0;
void(string err,...) error = #0;
string(float) ftos = #0;
float(entity e, float channel) getsoundtime = #0;
float(optional float timetype) gettime = #0;
__double(optional int timetype) gettimed = #0;
void() ignore = #0;
float(string s) isfunction = #0;
string(string javascript) js_run_script = #0;
float(float,...) min = #0;
string(string dnsname, optional float defport) netaddress_resolve = #0;
void(string text,...) print = #0;
float(string sample) soundlength = #0;
string(float uselocaltime, string format, ...) strftime = #0;
float(string) strlen = #0;
string(string s, float start, float length) substring = #0;
void(string format, float value) printfloat = #0;
void(string format, vector value) printvec = #0;
string(string s, ...) strcat = #0;
void() traceoff = #0;
void() traceon = #0;
float(string uril, float id, optional string postmimetype, optional string postdata) uri_get = #0;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { if (s) print("[", s, "]\n"); else print("null\n"); };

void() times =
{
	local float before;
	local __double now, cached;
	print("times\n");
	// FTEBI-14.1
	quoted(strftime(0, "100%% ", "done")); quoted(strftime(1, ""));
	line(strlen(strftime(0, "%F"))); line(strlen(strftime(1, "%R"))); line(strlen(strftime(0, "%Y-%m-%d %H:%M:%S")));
	// FTEBI-14.2
	before = gettime(1);
	line(gettime(0) > 0); line(gettime(1) >= before); line(gettime(9) == gettime(0)); line(gettime() == gettime(0));
	now = gettimed(1i); cached = gettimed(0i); line(now == cached);
	now = gettimed(1i); now = gettimed(); line(now == cached);
	now = gettimed(1i); while (gettimed(1i) == now) {} now = gettimed(1i) - now; line(now > 0 && now < 0.5);
};

void(float sec, float min, float hour, float day, float month, float year, string text) timeofday =
{
	print("time of day\n");
	line(sec >= 0 && sec < 61 && min >= 0 && min < 60 && hour >= 0 && hour < 24);
	line(day >= 1 && day < 32 && month >= 0 && month < 12 && year >= 1970);
	line(strlen(text)); quoted(substring(text, -4, 4) == ftos(year) ? "same year" : text);
};

void() first = { print("first\n"); };
void(string a, string b) second = { quoted(a); quoted(b); };
void() changed = { print("changed\n"); };
var void() held = first;

void() functions =
{
	print("functions\n");
	// FTEBI-14.3
	line(isfunction("first")); line(isfunction("nothing")); line(isfunction("held")); line(isfunction("isfunction"));
	line(isfunction("line")); line(isfunction("")); line(isfunction("self"));
	callfunction("changed"); callfunction("one", "two", "second"); callfunction("nothing"); callfunction("held");
	callfunction("");
	calltimeofday();
};

void() requests =
{
	print("requests\n");
	// FTEBI-14.4
	cvar_set("pr_enable_uriget", "0");
	line(uri_get("http://example.invalid/", 3));
	quoted(netaddress_resolve("internalserver", 5)); quoted(netaddress_resolve("QLoopBack"));
	quoted(netaddress_resolve("QLoopBack", 27500)); quoted(netaddress_resolve("QLoopBack:12", 27500));
	quoted(netaddress_resolve("QLoopBack:70000")); quoted(netaddress_resolve("QLoopBacks", 3));
	quoted(netaddress_resolve("example.invalid", 27500)); quoted(netaddress_resolve(""));
};

void() test =
{
	local string longest;
	cvar_set("developer", "0");
	times(); functions(); requests();
	// FTEBI-14.7
	line(getsoundtime(world, 1)); line(soundlength("misc/null.wav")); ignore();
	quoted(js_run_script("1+1"));
	// FTEBI-14.6
	traceon(); traceoff(); breakpoint();
	cvar_set("developer", "1"); error("for a ", "developer\n");
	// FTEBI-14.8
	printfloat("a %s b %s%d\n", 1.5); printvec("%s\n", '1 2.25 3'); printfloat("none\n", 1);
	longest = "0123456789012345678901234567890123456789"; longest = strcat(longest, longest, longest, longest, longest);
	longest = strcat(longest, longest, longest, longest, longest); longest = strcat(longest, longest);
	printfloat(strcat(longest, "0123456789012345678901234567890123456789%s34\n"), 125); print("\n");
	printfloat(strcat(longest, "01234567890123456789012345678901234567890%s34\n"), 125); print("\n");
	printfloat(strcat(longest, "01234567890123456789012345678901234567890123%s34\n"), 125); print("\n");
	printfloat(strcat(longest, "0123456789012345678901234567890123456789012345678901234567890\n"), 125); print("\n");
	 cvar_set("developer", "0");
	error("the ", "end");
};
