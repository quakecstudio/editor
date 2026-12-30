// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that read and make text.
void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };

void() compare =
{
	print("compare\n");
	line(strncmp("same", "same"));
	line(strncmp("", ""));
	line(strncmp("abcdef", "abcxyz", 3));
	line(strncmp("abcdef", "abcdef", 100));
	// spec FTEBI-3.5: the second offset is not read
	line(strncmp("xxabc", "abc", 3, 2, 0) == 0);
	line(strncmp("xxabc", "yabc", 3, 2, 1) == 0);
	line(strncmp("abc", "abc", 0));
	line(strcasecmp("SaMe", "sAmE"));
	line(strcasecmp("a", "b") < 0);
	line(strcasecmp("b", "A") > 0);
	line(strcasecmp("ab", "a") > 0);
	line(strncasecmp("ABCdef", "abcXYZ", 3));
	line(strncasecmp("xxABC", "abc", 3, 2, 0) == 0);
	line(strncasecmp("xxABC", "yabc", 3, 2, 1) == 0);
};

void() info =
{
	local string i;
	print("info\n");
	// spec FTEBI-3.9: keys and values between backslashes
	i = infoadd("", "name", "player");
	quoted(i);
	i = infoadd(i, "team", "red");
	quoted(i);
	i = infoadd(i, "name", "other");
	quoted(i);
	quoted(infoget(i, "name"));
	quoted(infoget(i, "team"));
	quoted(infoget(i, "none"));
	quoted(infoget("", "none"));
	quoted(infoadd(i, "team", ""));
	quoted(infoadd(i, "*star", "1"));
	quoted(infoadd(i, "a\\b", "1"));
	quoted(infoadd(i, "a", "b\\c"));
	quoted(infoadd(i, "a", "b\"c"));
	quoted(infoget("\\a\\1\\b\\2", "b"));
	quoted(infoget("a\\1\\b\\2", "b"));
};

void() pad =
{
	print("pad\n");
	// spec FTEBI-3.6: spaces after the text, or before it for a negative length
	quoted(strpad(6, "abc"));
	quoted(strpad(-6, "abc"));
	quoted(strpad(2, "abc"));
	// spec FTEBI-2.6: too much to print, so its end is lost
	quoted(strpad(-2, "abc"));
	quoted(strpad(0, "abc"));
	quoted(strpad(8, "a", "b", "c"));
	quoted(strtrim("  abc  "));
	quoted(strtrim("\t abc d \n"));
	quoted(strtrim("   "));
	quoted(strtrim(""));
};

void() characters =
{
	print("characters\n");
	// spec FTEBI-3.7: a character for each number
	quoted(chr2str(65, 66, 67));
	print_codes(chr2str(65, 200, 255, 256, 321));
	print_codes(chr2str(0xe041));
	line(str2chr("abc", 0));
	line(str2chr("abc", 2));
	line(str2chr("abc", 3));
	line(str2chr("abc", 9));
	line(str2chr("abc", -1));
	line(str2chr("abc", -4));
	// spec FTEBI-3.3: letters, digits and colours changed
	quoted(strconv(1, 0, 0, "Hello World 123"));
	quoted(strconv(2, 0, 0, "Hello World 123"));
	print_codes(strconv(0, 1, 0, "aZ9"));
	print_codes(strconv(0, 2, 0, "aZ9"));
	print_codes(strconv(0, 3, 0, "aZbY9"));
	print_codes(strconv(0, 4, 0, "aZbY9"));
	print_codes(strconv(0, 0, 1, "aZ9 !"));
	print_codes(strconv(0, 0, 2, "aZ9 !"));
	print_codes(strconv(0, 0, 3, "aZ9 !"));
	print_codes(strconv(1, 2, 4, "aZ9 !"));
	print_codes(strconv(2, 5, 5, "aZ9 !"));
	print_codes(strconv(0, 6, 6, "aZ9 !"));
	quoted(strtolower("Hello World 123"));
	quoted(strtoupper("Hello World 123"));
	print_codes(strtoupper(chr2str(225, 97)));
	print_codes(strtolower(chr2str(193, 65)));
};

void() finding =
{
	print("find\n");
	line(strstrofs("hello world", "o"));
	line(strstrofs("hello world", "o", 5));
	line(strstrofs("hello world", "z"));
	line(strstrofs("hello world", "", 3));
	line(strstrofs("hello", "l", 100));
	line(strstrofs("hello", "h", 1));
	line(strstrofs("hello", "h", -1));
};

void() parts =
{
	print("parts\n");
	quoted(substring("hello world", 0, 5));
	quoted(substring("hello world", 6, 100));
	quoted(substring("hello world", -5, 3));
	quoted(substring("hello world", 2, -2));
	quoted(substring("hello world", -100, 3));
	quoted(substring("hello world", 100, 3));
	quoted(substring("hello world", 4, 0));
	quoted(substring("hello world", 4, -100));
	quoted(substring("", 0, 1));
	// spec FTEBI-3.1: any number of strings, joined
	quoted(strcat("a", "b", "c", "d", "e", "f", "g", "h"));
	quoted(strcat("a"));
	line(strlen(""));
	line(strlen("hello"));
	// spec FTEBI-3.8: every place the text is found, from left to right
	quoted(strreplace("l", "L", "hello world"));
	quoted(strreplace("l", "", "hello world"));
	quoted(strreplace("", "x", "hello"));
	quoted(strreplace("aa", "b", "aaaaa"));
	quoted(strreplace("a", "aa", "banana"));
	quoted(strreplace("z", "y", "hello"));
	quoted(strireplace("L", "x", "helLo"));
	quoted(strireplace("HE", "", "hehHe"));
};

void() colours =
{
	print("colours\n");
	// spec FTEBI-3.4: marks for colours are not characters
	line(strlennocol("plain"));
	line(strlennocol("^1red^7white"));
	line(strlennocol("^x123abc"));
	line(strlennocol("^^"));
	line(strlennocol("a^"));
	line(strlennocol("^&12b"));
	line(strlennocol("^[text\\key\\value^]"));
	line(strlennocol("^mbold^m ^bblink^b"));
	print_codes(strdecolorize("plain"));
	print_codes(strdecolorize("^1red^7white"));
	print_codes(strdecolorize("^x123abc"));
	print_codes(strdecolorize("^^1"));
	print_codes(strdecolorize("a^"));
	print_codes(strdecolorize("^&12b"));
	print_codes(strdecolorize("^[text\\key\\value^]"));
	print_codes(strdecolorize("^mbold^m ^bblink^b"));
};

void() kept =
{
	local string a, b;
	print("kept\n");
	a = ftos(1);
	b = ftos(2);
	quoted(strcat(a, b));
	a = strzone("kept ", "text");
	quoted(a);
	strunzone(a);
	// spec FTEBI-2.5: only for a developer
	dprint("not a developer\n");
};

// spec FTEBI-3.2: with the setting on, a character is what the text's encoding says
void() encoded =
{
	local string s;
	print("encoded\n");
	s = "h\xc3\xa9llo \xe2\x82\xac!";
	line(strlen(s));
	cvar_set("utf8_enable", "1");
	cvar_set("com_parseutf8", "1");
	line(strlen(s));
	line(str2chr(s, 1)); line(str2chr(s, 6)); line(str2chr(s, -2));
	print_codes(substring(s, 1, 2));
	print_codes(chr2str(233, 0x20ac, 65));
	line(strstrofs(s, "l"));
	cvar_set("com_parseutf8", "-1");
	line(strlen(s)); line(str2chr(s, 1));
	print_codes(chr2str(233, 0x20ac, 65));
	cvar_set("com_parseutf8", "0");
	cvar_set("utf8_enable", "0");
};

void() test =
{
	compare();
	info();
	pad();
	characters();
	finding();
	parts();
	colours();
	kept();
	encoded();
};
