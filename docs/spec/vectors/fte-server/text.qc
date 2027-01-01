// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that make and read text (FTEBI-2.6, FTEBI-3).
void(string s, ...) dprint = #25;
string(float f) ftos = #26;
void(string name, string value) cvar_set = #72;
float(string s) call_strlen = #114;
string(string s, ...) strcat = #115;
string(string s, float start, float length) substring = #116;
string(string s, ...) strzone = #118;
void(string s) strunzone = #119;
string(string s, string sub, ...) instr = #206;
float(string s, string sub, optional float start) strstrofs = #221;
float(string s, optional float ofs) str2chr = #222;
string(float c, ...) chr2str = #223;
string(float ccase, float calpha, float cnum, string s, ...) strconv = #224;
string(float pad, string s, ...) strpad = #225;
string(string info, string key, string value, ...) infoadd = #226;
string(string info, string key) infoget = #227;
float(string a, string b, float len, optional float aofs, optional float bofs) strncmp = #228;
float(string a, string b) strcasecmp = #229;
float(string a, string b, float len, optional float aofs, optional float bofs) strncasecmp = #230;
string(string s) strtrim = #0:strtrim;
__variant(int bytes) createbuffer = #0:createbuffer;
void(string s, ...) print = #339;
float(string s) strlennocol = #476;
string(string s) strdecolorize = #477;
string(string s) strtolower = #480;
string(string s) strtoupper = #481;
string(string find, string with, string s) strreplace = #484;
string(string find, string with, string s) strireplace = #485;

void(string name, float n) number = { dprint(name, " ", ftos(n), "\n"); };
void(string name, string s) text = { dprint(name, " [", s, "]\n"); };
// The bytes of `s`, since the console writes some of them its own way.
void(string name, string s) bytes = {
	local float i, n;
	dprint(name);
	n = call_strlen(s);
	for (i = 0; i < n; i = i + 1)
		dprint(" ", ftos(str2chr(s, i)));
	dprint("\n");
};

void() basic = {
	local string s;
	number("strlen", call_strlen("abc")); number("strlen of none", call_strlen(""));
	text("strcat", strcat("a", "", "b", "c")); text("strzone", strzone("a", "b"));
	s = strzone("kept"); strunzone(s); text("unzoned", s);
	text("substring", substring("abcdef", 1, 3)); text("from the end", substring("abcdef", -3, 2));
	text("to the end", substring("abcdef", 1, -1)); text("but one", substring("abcdef", 1, -2));
	text("past the end", substring("abcdef", 9, 2)); text("none", substring("abcdef", 2, 0));
	text("before the start", substring("abc", -9, 2)); text("too long", substring("abc", 1, 99)); text("ends too early", substring("abc", 1, -5));
	text("instr", instr("abcabc", "bc")); text("joined", instr("abcabc", "c", "a")); text("not in", instr("abc", "x"));
	number("strstrofs", strstrofs("abcabc", "c")); number("after", strstrofs("abcabc", "c", 3));
	number("not found", strstrofs("abcabc", "x")); number("before", strstrofs("abc", "a", -1));
	number("at the end", strstrofs("abc", "", 3)); number("past", strstrofs("abc", "", 4));
	number("str2chr", str2chr("abc")); number("second", str2chr("abc", 1)); number("last", str2chr("abc", -1));
	number("end", str2chr("abc", 3)); number("outside", str2chr("abc", 4)); number("too far back", str2chr("abc", -4));
	text("strtrim", strtrim(" \t\r\n a b \t\n")); text("only spaces", strtrim(" \t ")); text("nothing", strtrim(""));
};

void() characters = {
	bytes("chr2str", chr2str(65, 200, 255)); bytes("past a byte", chr2str(256, 0x263a, 65));
	bytes("one of Quake's", chr2str(0xe041, 0xe0c1)); bytes("ends at 0", chr2str(65, 0, 66));
	cvar_set("com_parseutf8", "0");
	bytes("the last of 16 bits", chr2str(0xffff)); bytes("Quake's encoding", chr2str(256, 0x263a, 0x1f600)); bytes("Quake's own", chr2str(0xe041, 0xe0c1, 0xe009));
	cvar_set("com_parseutf8", "-1");
	bytes("Latin", chr2str(256, 0x1f600)); bytes("Latin of Quake's", chr2str(0xe041, 0xe0c1));
	cvar_set("com_parseutf8", "1"); cvar_set("utf8_enable", "1");
	bytes("UTF-8", chr2str(0xe9, 0x263a, 0x1f600));
	number("characters", call_strlen(chr2str(97, 0xe9, 0x263a, 98))); number("code", str2chr(chr2str(97, 0xe9), 1));
	number("last code", str2chr(chr2str(97, 0xe9, 0x263a), -1)); number("found at", strstrofs(chr2str(0xe9, 0x263a, 98), "b"));
	number("found after", strstrofs(chr2str(98, 0xe9, 98), "b", 1));
	number("part", str2chr(substring(chr2str(0xe9, 0x263a, 98), 1, 1))); number("part has", call_strlen(substring(chr2str(0xe9, 0x263a, 98), -2, 9)));
	number("compared", strncmp(chr2str(0xe9, 97), chr2str(0xe9, 98), 1)); number("differ", strncmp(chr2str(0xe9, 97), chr2str(0xe9, 98), 2));
	cvar_set("utf8_enable", "0"); number("bytes", call_strlen(chr2str(97, 0xe9, 0x263a, 98)));
};

void() comparing = {
	number("same", strncmp("abc", "abd", 2)); number("less", strncmp("abc", "abd", 3)); number("more", strncmp("b", "a", 9));
	number("first offset", strncmp("xabc", "abc", 3, 1)); number("second offset unread", strncmp("abc", "xabc", 3, 0, 1));
	number("past the end", strncmp("abc", "", 3, 9)); number("nothing", strncmp("a", "b", 0));
	number("any case", strncasecmp("ABC", "abd", 2)); number("less in any case", strncasecmp("ABC", "abd", 3));
	number("more in any case", strncasecmp("abd", "ABC", 3)); number("both offsets", strncasecmp("xABC", "yyabc", 3, 1, 2));
	number("whole", strcasecmp("Quake", "qUAKE")); number("longer", strcasecmp("quakec", "QUAKE")); number("shorter", strcasecmp("Quak", "quake"));
};

void() making = {
	local string s;
	local float i;
	text("strpad", strpad(5, "abc")); text("before", strpad(-5, "abc")); text("as wide", strpad(3, "abc")); text("no width", strpad(0, "abc")); text("wider", strpad(2, "abc"));
	text("joined", strpad(6, "a", "b"));
	s = strpad(-2, "abc"); number("wider than before", call_strlen(s)); text("its end", substring(s, -3, 3));
	number("widest", call_strlen(strpad(9999, "abc")));
	text("strreplace", strreplace("ab", "xyz", "abcabAB")); text("any case", strireplace("ab", "-", "abcabAB")); text("empty", strreplace("", "x", "abc"));
	text("not again", strreplace("a", "aa", "aba")); text("taken out", strreplace("b", "", "abcb"));
	s = "0123456789abcdef";
	for (i = 0; i < 9; i = i + 1)
		s = strcat(s, s);
	number("long", call_strlen(s)); number("replaced", call_strlen(strreplace("0", "0", s))); number("replaced by more", call_strlen(strreplace("0", "0000", s)));
	number("doubled", call_strlen(strcat(s, s))); number("joined at most", call_strlen(strcat(strcat(s, s), strcat(s, s), strcat(s, s), strcat(s, s), strcat(s, s))));
	number("lower", call_strlen(strtolower(substring(s, 0, 8191))));
	number("strconv", call_strlen(strconv(0, 0, 0, s)));
	cvar_set("dpcompat_strcat_limit", "5"); text("limited", strcat("abc", "def", "g")); cvar_set("dpcompat_strcat_limit", "");
	text("strtolower", strtolower("aBcXyZ_0")); text("strtoupper", strtoupper("aBcXyZ_0"));
	cvar_set("com_parseutf8", "0");
	bytes("Quake's lower", strtolower(chr2str(0xc1, 0x41, 0xc9))); bytes("Quake's upper", strtoupper(chr2str(0xe1, 0x61, 0xe9)));
	cvar_set("com_parseutf8", "1");
	bytes("UTF-8 upper", strtoupper(chr2str(0x61, 0xe9, 0x263a)));
	text("lower", strconv(1, 0, 0, "aBc1")); text("upper", strconv(2, 0, 0, "aBc1", "d"));
	bytes("red", strconv(0, 2, 2, "aB1!")); bytes("white", strconv(0, 1, 1, chr2str(0xe1, 0xc2, 0xb1, 0xa1)));
	bytes("special", strconv(0, 0, 3, "12")); bytes("other special", strconv(0, 0, 4, "12"));
	bytes("alternate", strconv(0, 5, 0, "abcd")); bytes("other alternate", strconv(0, 6, 0, "abcd"));
	bytes("case and colour", strconv(2, 2, 1, "az", chr2str(0xe1)));
};

void() marked = {
	number("plain", strlennocol("abc")); number("colour", strlennocol("^1a^xf80b^&12c")); text("without", strdecolorize("^1a^xf80b^&12c"));
	text("styles", strdecolorize("^ba^md^ae^hf^sg^rh^di")); bytes("a caret", strdecolorize("a^^b")); bytes("no mark", strdecolorize("a^zb^"));
	text("bad terminal", strdecolorize("^&zzb")); text("no terminal colour", strdecolorize("^&--b")); text("bad rich", strdecolorize("^xggga"));
	text("a link", strdecolorize("a^[text\\key\\value^]b")); text("link with colour", strdecolorize("^[^1te^2xt^]b"));
	text("no link", strdecolorize("a^]b")); text("open link", strdecolorize("a^[b\\c")); bytes("two links", strdecolorize("^[a^[b\\c^]d"));
	text("by number", strdecolorize("^U0041^{42}^{43 ")); text("ampersands", strdecolorize("&cf80a&rb&cgggc&d"));
	bytes("past 16 bits", strdecolorize("^{1f600}"));
	bytes("not a character", strdecolorize("^{110000}")); bytes("UTF-8", strdecolorize(chr2str(0xc3, 0xa9))); bytes("no UTF-8", strdecolorize(chr2str(97, 0xe9, 98, 0xc3, 0xa9)));
	bytes("in UTF-8", strdecolorize("^`u8:a`=b")); bytes("KOI8", strdecolorize(strcat("=`k8:", chr2str(0xc1, 0xb3, 0x61, 0x33), "`=b")));
	bytes("first byte", strdecolorize(chr2str(1, 97))); bytes("a first 3", strdecolorize(chr2str(3, 97)));
	cvar_set("dpcompat_console", "1"); bytes("for DarkPlaces", strdecolorize(chr2str(3, 97))); cvar_set("dpcompat_console", "0");
	text("digits of any kind", strdecolorize("^U004A^U041g^U003z")); text("no part", strdecolorize("a=`b^`c=`k8")); bytes("the last character", strdecolorize("^{10ffff}"));
	bytes("past a part's step", strdecolorize(strcat("^`u8:", strpad(31, "a"), chr2str(0xc3, 0xa9))));
	number("a long part", strlennocol(strcat("^`u8:", strpad(1500, "a")))); number("cut in a part", strlennocol(strcat("^`u8:", strpad(991, "a"), chr2str(0xc3, 0xa9), "b")));
	number("the longest", strlennocol(strcat(strpad(4095, "a"), strpad(4095, "a"), "abc"))); number("of two", strlennocol(strcat(strpad(4095, "a"), strpad(4090, "a"), "^{1f600}^{1f600}^{1f600}^{1f600}")));
	cvar_set("ezcompat_markup", "0"); text("ampersands are text", strdecolorize("&cf80a&rb")); text("nor KOI8", strdecolorize("=`k8:a`=b")); cvar_set("ezcompat_markup", "1");
	cvar_set("com_parseutf8", "0"); bytes("Quake's", strdecolorize(chr2str(97, 0xe1, 5, 127, 128, 0x9f, 0xa0))); number("Quake's length", strlennocol(chr2str(97, 0xe1, 5)));
	cvar_set("com_parseutf8", "-1"); bytes("Latin", strdecolorize(chr2str(97, 0xe1, 5, 128))); cvar_set("com_parseutf8", "1");
};

void() information = {
	local string s;
	text("infoget", infoget("\\a\\1\\b\\2", "b")); text("none", infoget("\\a\\1", "c")); text("no first", infoget("a\\1\\b\\2", "a"));
	text("infoadd", infoadd("\\a\\1", "b", "2")); text("joined", infoadd("", "b", "2", "3")); text("changed", infoadd("\\a\\1\\b\\2", "a", "3"));
	text("taken away", infoadd("\\a\\1\\b\\2", "a", "")); text("a backslash", infoadd("\\a\\1", "b\\", "2")); text("a quote", infoadd("\\a\\1", "b", "\""));
	bytes("low bytes", infoadd("", "a", "x\ty\rz")); text("a key with no value", infoget("\\a", "a"));
	s = strpad(300, "k"); text("a long key", infoadd("\\a\\1", s, "2"));
	s = strcat("\\a\\", strpad(1000, "k")); s = strcat(s, "\\b\\", strpad(1000, "k")); s = strcat(s, "\\c\\", strpad(1000, "k")); s = strcat(s, "\\d\\", strpad(1000, "k"));
	number("full", call_strlen(infoadd(s, "e", strpad(200, "k")))); number("room", call_strlen(infoadd(s, "e", "k")));
	number("changed when full", call_strlen(infoadd(s, "a", strpad(1021, "k"), strpad(300, "k")))); number("still there", call_strlen(infoget(infoadd(s, "a", strpad(1021, "k"), strpad(300, "k")), "a")));
	s = strcat("\\*ver\\", strpad(200, "v"), s); number("the version", call_strlen(s)); number("goes first", call_strlen(infoadd(s, "a", strpad(1021, "k"))));
	s = strcat("\\a\\", strpad(1021, "k")); number("a long value", call_strlen(infoget(strcat(s, "\\b\\2"), "a"))); text("after it", infoget(strcat(s, "\\b\\2"), "b"));
	s = strcat(s, "k"); number("a longer value", call_strlen(infoget(strcat(s, "\\b\\2"), "a"))); text("after it", infoget(strcat(s, "\\b\\2"), "b"));
};

void() printing = {
	local string s;
	local float i;
	s = "0123456789abcdef";
	for (i = 0; i < 8; i = i + 1)
		s = strcat(s, s);
	dprint(strcat(substring(s, 0, 4080), "0123456789abcdefgh\n")); dprint("\n"); print("print", "ed\n");
	number("joined", call_strlen(strpad(1, s, s)));
};

void() test = { cvar_set("com_parseutf8", "1"); basic(); characters(); comparing(); making(); marked(); information(); printing(); };
