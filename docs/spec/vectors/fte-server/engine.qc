// SPDX-License-Identifier: GPL-3.0-or-later
// Digests and encodings, the time, and calls of the program's own functions by name.

float(string text, ...) strhash = #0;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { if (s) print("[", s, "]\n"); else print("null\n"); };

void() digests =
{
	local int *memory;
	print("digests\n");
	// spec FTEBI-13.1
	line(crc16(0, "Hello")); line(crc16(1, "Hello")); line(crc16(1, "hEL", "LO")); line(crc16(0, ""));
	// spec FTEBI-13.6
	line(strhash("abc")); line(strhash("")); line(strhash("a", "bc"));
	// spec FTEBI-13.2
	quoted(digest_hex("MD4", "abc")); quoted(digest_hex("MD5", "a", "bc")); quoted(digest_hex("SHA1", "abc"));
	quoted(digest_hex("SHA2-224", "abc")); quoted(digest_hex("SHA224", "abc"));
	quoted(digest_hex("SHA2-256", "abc")); quoted(digest_hex("SHA256", "abc"));
	quoted(digest_hex("SHA2-384", "abc")); quoted(digest_hex("SHA384", "abc"));
	quoted(digest_hex("SHA2-512", "abc")); quoted(digest_hex("SHA512", "abc"));
	quoted(digest_hex("CRC16", "abc")); quoted(digest_hex("md5", "abc")); quoted(digest_hex("", ""));
	// spec FTEBI-13.3
	memory = memalloc(16);
	*memory = 0x00636261i;
	quoted(digest_ptr("MD5", memory, 3)); quoted(digest_ptr("MD5", memory, 4)); quoted(digest_ptr("MD5", memory, 0));
	quoted(digest_ptr("nothing", memory, 3));
};

void(string s) decoded =
{
	local int size;
	local string bytes;
	bytes = (string)base64decode(s, size);
	print(itos(size), " "); print_codes(bytes);
};

void() encodings =
{
	print("encodings\n");
	// spec FTEBI-13.4
	quoted(base64encode((void *)"f", 1)); quoted(base64encode((void *)"fo", 2)); quoted(base64encode((void *)"foo", 3));
	quoted(base64encode((void *)"foo", 0)); quoted(base64encode((void *)"\xff\xfe\xfd??>", 6));
	decoded("Zm9v"); decoded("Zm8="); decoded("Zg=="); decoded("Zg"); decoded("Z"); decoded("");
	decoded("Zm9vZg==Zm9v"); decoded("\n Zm9v"); decoded("\nZ\nm9v\nZm9v"); decoded("Pz8-Pz8_"); decoded("Zm9v!!!!");
	// spec FTEBI-13.5
	quoted(uri_escape("a b/c?d=e&f~g_h-i.j%")); quoted(uri_escape("\xff\x01")); quoted(uri_escape(""));
	quoted(uri_unescape("a%20b%2fc%2FD")); quoted(uri_unescape("%4")); quoted(uri_unescape("%zz%4z%"));
	quoted(uri_unescape("+%2B"));
};

void() times =
{
	local float before;
	print("times\n");
	// spec FTEBI-14.1
	quoted(strftime(0, "100%% ", "done")); quoted(strftime(1, ""));
	line(strlen(strftime(0, "%F"))); line(strlen(strftime(1, "%R"))); line(strlen(strftime(0, "%Y-%m-%d %H:%M:%S")));
	// spec FTEBI-14.2
	before = gettime(1);
	line(gettime(0) > 0); line(gettime(1) >= before); line(gettime(9) == gettime(0)); line(gettime() == gettime(0));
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
	// spec FTEBI-14.3
	line(isfunction("first")); line(isfunction("nothing")); line(isfunction("held")); line(isfunction("isfunction"));
	line(isfunction("line")); line(isfunction("")); line(isfunction("self"));
	callfunction("changed"); callfunction("one", "two", "second"); callfunction("nothing"); callfunction("held");
	callfunction("");
	calltimeofday();
};

void() requests =
{
	print("requests\n");
	// spec FTEBI-14.4
	cvar_set("pr_enable_uriget", "0");
	line(uri_get("http://example.invalid/", 3));
	quoted(netaddress_resolve("internalserver", 5)); quoted(netaddress_resolve("QLoopBack"));
	quoted(netaddress_resolve("QLoopBack", 27500)); quoted(netaddress_resolve("QLoopBack:12", 27500));
	quoted(netaddress_resolve("QLoopBack:70000")); quoted(netaddress_resolve("QLoopBacks", 3));
	quoted(netaddress_resolve("example.invalid", 27500)); quoted(netaddress_resolve(""));
};

void() test =
{
	digests(); encodings(); times(); functions(); requests();
	// spec FTEBI-14.7
	line(getsoundtime(world, 1)); line(soundlength("misc/null.wav")); ignore();
	quoted(js_run_script("1+1"));
	// spec FTEBI-14.6
	traceon(); traceoff(); breakpoint();
	cvar_set("developer", "1"); error("for a ", "developer\n"); cvar_set("developer", "0");
	error("the ", "end");
};
