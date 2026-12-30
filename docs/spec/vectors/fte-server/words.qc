// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that cut a text into words, and sprintf.

void(string s) quoted = { print("[", s, "]\n"); };

void(float n) list =
{
	local float i;
	print(ftos(n), ":");
	for (i = 0; i < n; i++)
		print(" ", ftos(argv_start_index(i)), "-", ftos(argv_end_index(i)), "[", argv(i), "]");
	print("\n");
};

void() programs =
{
	print("programs\n");
	// spec FTEBI-10.1
	list(tokenize("one two  three"));
	list(tokenize("  lead\ttab\nline "));
	list(tokenize(""));
	list(tokenize("   "));
	list(tokenize("a,b;c:d(e)f{g}h[i]"));
	list(tokenize("\"two words\" next"));
	list(tokenize("'single quoted' next"));
	list(tokenize("say \"a \"\"b\"\" c\" d"));
	list(tokenize("a // rest\nb"));
	list(tokenize("a /* in */ b"));
	list(tokenize("open \"never closed"));
	list(tokenize("a\"b c\"d"));
	list(tokenize("\"\" x"));
	list(tokenize("1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67"));
};

void() consoles =
{
	print("consoles\n");
	// spec FTEBI-10.2
	list(tokenize_console("a,b;c:d(e)f{g}"));
	list(tokenize_console("'single quoted' next"));
	list(tokenize_console("a /* in */ b"));
	list(tokenize_console("a // rest"));
	list(tokenize_console("\\\"c \\n\\t\\x41\\\\ \\\" end\" next"));
	list(tokenize_console("\"back\\\\slash\" b"));
	list(tokenize_console("\"es\\\"cape\" b"));
	cvar_set("dpcompat_console", "1");
	list(tokenize_console("\"back\\\\slash\" b"));
	list(tokenize_console("\"es\\\"cape\" b"));
	list(tokenize("\"es\\\"cape\" b"));
	quoted(argescape("say \"hi\" \\ now"));
	cvar_set("dpcompat_console", "0");
};

void() separators =
{
	print("separators\n");
	// spec FTEBI-10.3
	list(tokenizebyseparator("a,b,,c", ","));
	list(tokenizebyseparator("a, b,", ","));
	list(tokenizebyseparator(",", ","));
	list(tokenizebyseparator("", ","));
	list(tokenizebyseparator("10.0.0.1:27500", ".", ":"));
	list(tokenizebyseparator("a--b-c", "--", "-"));
	list(tokenizebyseparator("none", ","));
};

void() places =
{
	print("places\n");
	// spec FTEBI-10.4
	tokenize("one two three");
	quoted(argv(-1)); quoted(argv(-3)); quoted(argv(-4)); quoted(argv(3)); quoted(argv(1.9));
	print(ftos(argv_start_index(-1)), " ", ftos(argv_end_index(-1)), " ", ftos(argv_start_index(9)), " ", ftos(argv_end_index(-9)), "\n");
	// spec FTEBI-10.5
	quoted(argescape("plain")); quoted(argescape("")); quoted(argescape("two words"));
	quoted(argescape("say \"hi\"")); quoted(argescape("a\nb\tc")); quoted(argescape("a\tb")); quoted(argescape("$x 'y' \\"));
	quoted(argescape("$x 'y' \\ \"z\""));
	list(tokenize(argescape("a \"b\" $c\n'd'")));
};

void() numbers =
{
	print("numbers\n");
	// spec FTEBI-10.6
	quoted(sprintf("%d %i %5d|%-5d|%05d|%+d|% d", 3.7, 42, 7, 7, 7, 7, 7));
	quoted(sprintf("%f %.2f %8.3f %g %e", 1.5, 2.345, 3.14159, 0.0001, 12345.678));
	quoted(sprintf("%x %X %#x %o %u", 255, 255, 255, 8, 9));
	quoted(sprintf("%v|%.1v|%5.1v", '1 2.5 -3', '1 2.5 -3', '1 2.5 -3'));
	quoted(sprintf("%2$s %1$s", "one", "two"));
	quoted(sprintf("%*d|%-*d|%.*f", 5, 42, 5, 42, 1, 2.55));
	quoted(sprintf("%li %lx %hd", 70000, 0xffff, 3.0));
	quoted(sprintf("%p", 0x12ab));
	quoted(sprintf("100%% %d", 5));
	quoted(sprintf("%d %s|", 1));
};

void() writing =
{
	print("writing\n");
	quoted(sprintf("%s|%5s|%-5s|%.2s|%c%c", "abc", "abc", "abc", "abc", 65, 66));
	quoted(sprintf("%S %S", "plain", "say \"hi\""));
	// spec FTEBI-10.7
	quoted(sprintf("before %y after", 1));
	quoted(sprintf("before %.y after", 1));
	quoted(sprintf("before %*1d after", 1));
	quoted(sprintf("before %"));
};

void() widths =
{
	local string s;
	print("widths\n");
	// spec FTEBI-10.8
	cvar_set("utf8_enable", "1");
	cvar_set("com_parseutf8", "1");
	s = chr2str(233, 0x20ac, 65);
	print_codes(sprintf("%5s|%-5s|%.2s", s, s, s));
	print_codes(sprintf("%#6s|%#.2s", s, "ab"));
	print_codes(sprintf("%c|%3c|%-3c|", 233, 0x20ac, 0x20ac));
	print_codes(sprintf("%8S", s));
	cvar_set("com_parseutf8", "0");
	cvar_set("utf8_enable", "0");
};

void() test =
{
	programs();
	consoles();
	separators();
	places();
	numbers();
	writing();
	widths();
};
