// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that cut a text into words, and `sprintf` (FTEBI-10).
void(string s, ...) dprint = #25;
string(float f) ftos = #26;
void(string name, string value) cvar_set = #72;
string(string s, ...) strcat = #115;
float(string s) call_strlen = #114;
string(float c, ...) chr2str = #223;
string(float pad, string s, ...) strpad = #225;
float(string s) tokenize = #441;
string(float n) argv = #442;
float(string s, string separator, ...) tokenizebyseparator = #479;
float(string s) tokenize_console = #514;
float(float n) argv_start_index = #515;
float(float n) argv_end_index = #516;
string(string s) argescape = #295;
string(string format, ...) sprintf = #627;

void(string name, string s) text = { dprint(name, " [", s, "]\n"); };
void(string name, float n) number = { text(name, ftos(n)); };
void(float count) words = {
	local float i;
	dprint(ftos(count));
	for (i = 0; i < count; i = i + 1)
		dprint(" [", argv(i), "] ", ftos(argv_start_index(i)), "-", ftos(argv_end_index(i)));
	dprint("\n");
};

void() cutting = {
	words(tokenize("one  two\tthree")); words(tokenize("a{b}(c)[d]:e,f;g")); words(tokenize("\"two words\" 'and these'x")); words(tokenize("\"a\"\"b\" \"open"));
	words(tokenize("a // a comment\nb")); words(tokenize("a /* no comment */ b")); words(tokenize("")); words(tokenize("  ")); words(tokenize("\\\"a\\nb\\\"c\" d"));
	words(tokenize("a\\b \"c\\d\"")); words(tokenize("a\"b c\"d")); words(tokenize("'' \"\"")); words(tokenize("'a''b' c"));
	words(tokenize_console("a{b}(c) 'd e' f,g")); words(tokenize_console("a /* a comment */ b")); words(tokenize_console("a /* open")); words(tokenize_console("\\\"\\t\\x41\\q\\$\" b"));
	cvar_set("dpcompat_console", "1"); words(tokenize("\"a\\\"b\\\\c\\d\" e")); words(tokenize("\"a\"\"b\"")); words(tokenize_console("\"a\\\"b\" c")); cvar_set("dpcompat_console", "0");
	words(tokenizebyseparator("a,b,,c", ",")); words(tokenizebyseparator("a--b-c", "-", "--")); words(tokenizebyseparator("a--b-c", "--", "-")); words(tokenizebyseparator("", ","));
	words(tokenizebyseparator(",", ",")); words(tokenizebyseparator("abc", "x")); words(tokenizebyseparator("a1b2c3d4e5f6g7h", "1", "2", "3", "4", "5", "6", "7"));
	tokenize("a b c"); text("last", argv(-1)); text("first from the end", argv(-3)); number("too far back", argv(-4) == ""); number("outside", argv(3) == "");
	number("start", argv_start_index(-1)); number("end", argv_end_index(-1)); number("no start", argv_start_index(3)); number("no end", argv_end_index(-4));
};

void() many = {
	local string s;
	local float i;
	s = "a ";
	for (i = 0; i < 8; i = i + 1)
		s = strcat(s, s);
	number("many words", tokenize(s)); text("the last", argv(255));
};

void() quoting = {
	text("argescape", argescape("a b")); text("nothing", argescape("")); text("a quote", argescape("a\"b")); text("a line", argescape("a\nb\\c'd$e\tf")); text("a backslash", argescape("a\\b")); text("a tab", argescape("a\tb")); text("a dollar", argescape("a$b")); text("a return", argescape("a\rb"));
	tokenize(argescape("a \"b\"\nc")); text("read back", argv(0));
	cvar_set("dpcompat_console", "1"); text("DarkPlaces' way", argescape("a\"b\\c")); cvar_set("dpcompat_console", "0");
	number("the longest", call_strlen(argescape(strcat(strpad(4095, "a"), strpad(4095, "a"), strpad(4095, "a")))));
};

void() formatting = {
	local string s;
	text("sprintf", sprintf("%d %5.2f %s %%", 3, 1.5, "abc")); text("wide", sprintf("%6s|%-6s|%.2s|%06d|%+d", "abc", "abc", "abc", 42, 42)); text("integers", sprintf("%i %x %#X %o %u", 7i, 255i, 255i, 8i, 7i));
	text("floats", sprintf("%g %e %G", 0.0001, 12345.678, 100000.0 * 100000.0)); text("vector", sprintf("%v %.1v", '1 2 3', '1.25 2 3')); text("by place", sprintf("%2$s %1$s", "a", "b")); text("star", sprintf("%*d|%-*d", 5, 42, 5, 42));
	text("a character", sprintf("%c%3c", 65, 66)); text("quoted", sprintf("%S %S", "a b", "a\"b")); text("not given", sprintf("%s %d|", "a"));
	text("a bad one", sprintf("ab %y cd", 1)); text("an unfinished one", sprintf("ab %"));
	number("long", call_strlen(sprintf("%5000s", "a"))); number("longer", call_strlen(sprintf("%70000s", "a")));
	cvar_set("utf8_enable", "1"); cvar_set("com_parseutf8", "1");
	number("in characters", call_strlen(sprintf("%4s", chr2str(0xe9, 0x263a)))); number("in bytes", call_strlen(sprintf("%#4s", chr2str(0xe9, 0x263a))));
	number("cut in characters", call_strlen(sprintf("%.1s", chr2str(0xe9, 0x263a)))); number("a wide character", call_strlen(sprintf("%3c", 0x263a)));
	number("a cut character", call_strlen(sprintf("%-4s|", chr2str(0xe9)))); text("one byte", sprintf("%#c", 65)); s = sprintf("%#c", 0xe9); cvar_set("utf8_enable", "0"); number("one past ASCII", call_strlen(s)); cvar_set("utf8_enable", "1"); number("quoted characters", call_strlen(sprintf("%6S|", chr2str(0xe9))));
	cvar_set("utf8_enable", "0");
};

void() test = { cutting(); many(); quoting(); formatting(); };
