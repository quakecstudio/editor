// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that read and write files, and those that search for them.

void(float n) line = { print(ftos(n), "\n"); };
void(int n) whole = { print(itos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };

void(string name, float mode) show =
{
	local float f, i;
	local string s;
	f = fopen(name, mode);
	print(name, " ", ftos(f), "\n");
	if (f < 0)
		return;
	for (i = 0; i < 8; i++)
	{
		s = fgets(f);
		if (!s)
			break;
		print_codes(s);
	}
	fclose(f);
};

void() names =
{
	print("names\n");
	// spec FTEBI-11.1
	show("both.txt", 0); show("data/both.txt", 0); show("lines.txt", 0);
	show("", 0); show("/etc/hosts", 0); show("a:b", 0); show("a\\b", 0); show("../both.txt", 0); show("a..b", 0);
	show("nothing.txt", 0); show("BOTH.TXT", 0);
	// spec FTEBI-11.2
	show("secret.cfg", 0); show("configs/secret.cfg", 0);
	// spec FTEBI-11.3
	line(fopen("both.txt", 9)); line(fopen("both.txt"));
	show("both.txt", 3); show("lines.txt", 4);
};

void() writing =
{
	local float f, g;
	print("writing\n");
	// spec FTEBI-11.5
	f = fopen("made.txt", 2);
	fputs(f, "one\n", "two", "\n");
	show("made.txt", 0);
	line(fexists("data/made.txt"));
	fclose(f);
	show("made.txt", 0);
	line(fexists("data/made.txt")); line(fexists("made.txt")); line(fexists("lines.txt"));
	f = fopen("made.txt", 1);
	fputs(f, "three");
	fclose(f);
	show("data/made.txt", 0);
	f = fopen("new.txt", 1); fputs(f, "new"); fclose(f); show("new.txt", 0);
	f = fopen("lines.txt", 1); fputs(f, "own"); fclose(f); show("lines.txt", 0); fremove("lines.txt");
	// a file for reading takes nothing
	f = fopen("made.txt", 0); fputs(f, "no"); quoted(fgets(f)); fclose(f);
	f = fopen("sub/made.txt", 2); fputs(f, "sub"); g = fopen("other.txt", 2); line(g); fclose(f); fclose(g);
	show("sub/made.txt", 0);
};

void() handles =
{
	print("handles\n");
	fclose(5); fclose(1000); fclose(-1); fclose(1256);
	quoted(fgets(5)); quoted(fgets(1003)); fputs(5, "x"); fputs(1003, "x");
	whole(fseek(1003)); whole(fsize(5));
};

void() places =
{
	local float f;
	local int size;
	local float *p;
	print("places\n");
	// spec FTEBI-11.9
	f = fopen("lines.txt", 0);
	whole(fsize(f)); whole(fseek(f)); quoted(fgets(f)); whole(fseek(f, 0)); quoted(fgets(f)); whole(fseek(f, 100)); quoted(fgets(f)); whole(fseek(f));
	fclose(f);
	f = fopen("room.txt", 2);
	fputs(f, "abcdef"); whole(fseek(f, 2)); fputs(f, "XY"); whole(fseek(f)); whole(fsize(f));
	whole(fseek(f, 8)); fputs(f, "z"); whole(fsize(f));
	quoted(fgets(f)); fseek(f, 0); print_codes(fgets(f));
	whole(fsize(f, 3)); whole(fsize(f)); whole(fsize(f, 5)); whole(fsize(f));
	fclose(f);
	show("room.txt", 0);
	// spec FTEBI-11.10
	p = memalloc(16);
	p[0] = 1; p[1] = 2; p[2] = 3; p[3] = 0;
	f = fopen("bytes.bin", 2);
	whole(fwrite(f, p, 12)); whole(fread(f, p, 4));
	fclose(f);
	f = fopen("bytes.bin", 0);
	whole(fwrite(f, p, 12));
	p[0] = 0;
	whole(fread(f, p, 8)); line(p[0]); line(p[1]); line(p[2]);
	whole(fread(f, p, 8)); line(p[0]); line(p[1]);
	whole(fread(f, p, 8));
	fclose(f);
	whole(fread(1003, p, 4));
	memfree(p);
};

void() mapped =
{
	local float f;
	local string s;
	print("mapped\n");
	// spec FTEBI-11.11
	line(fopen("nothing.txt", 5));
	f = fopen("both.txt", 5);
	quoted(fgets(f)); quoted(fgets(f)); fputs(f, "no"); whole(fsize(f)); quoted(fgets(f));
	fclose(f);
	f = fopen("mapped.txt", 6, 8);
	fputs(f, "abcd"); s = fgets(f); quoted(s); whole(fsize(f)); whole(fseek(f)); fputs(f, "efghij"); whole(fseek(f));
	whole(fsize(f, 20)); whole(fsize(f, 6)); whole(fsize(f));
	fclose(f);
	show("mapped.txt", 0);
};

void() moving =
{
	print("moving\n");
	// spec FTEBI-11.6
	line(frename("made.txt", "moved.txt")); line(fexists("data/made.txt")); show("moved.txt", 0);
	line(frename("made.txt", "x.txt")); line(frename("lines.txt", "x.txt")); line(frename("/x", "y")); line(frename("moved.txt", ".."));
	fremove("moved.txt"); line(fremove("")); line(fexists("data/moved.txt"));
	line(fcopy("nothing.txt", "x.txt")); line(fcopy("", "x.txt")); line(fcopy("both.txt", "a:b"));
	rmtree("sub");
	quoted(whichpack("lines.txt")); quoted(whichpack("lines.txt", 2)); quoted(whichpack("nothing.txt"));
};

void() buffers =
{
	local float b, c, f;
	print("buffers\n");
	// spec FTEBI-11.12
	b = buf_create();
	line(buf_loadfile("lines.txt", b)); line(buf_getsize(b));
	print_codes(bufstr_get(b, 0)); print_codes(bufstr_get(b, 3)); print_codes(bufstr_get(b, 4));
	line(buf_loadfile("nothing.txt", b)); line(buf_loadfile("both.txt", 9)); line(buf_loadfile("a:b", b)); line(buf_loadfile("secret.cfg", b));
	c = buf_create();
	bufstr_add(c, "a", 1); bufstr_add(c, "b", 1); bufstr_add(c, "c", 1); bufstr_add(c, "d", 1); bufstr_add(c, "e", 1); bufstr_free(c, 1);
	f = fopen("list.txt", 2);
	line(buf_writefile(f, c)); fputs(f, "-\n"); line(buf_writefile(f, c, 1)); fputs(f, "-\n"); line(buf_writefile(f, c, 2, 2)); fputs(f, "-\n"); line(buf_writefile(f, c, 9)); line(buf_writefile(1003, c)); line(buf_writefile(f, 9));
	fclose(f);
	line(buf_loadfile("list.txt", b));
	quoted(buf_implode(b, "|"));
	buf_del(b); buf_del(c);
};

void(string pattern, float flags) find_files =
{
	local float h, i;
	h = search_begin(pattern, flags, 1);
	print(pattern, " ", ftos(h), " ", ftos(search_getsize(h)), ":");
	for (i = 0; i < search_getsize(h); i++)
	{
		print(" ", search_getfilename(h, i));
		if (substring(search_getfilename(h, i), -1, 1) != "/")
			print("=", ftos(search_getfilesize(h, i)));
	}
	print("\n");
	search_end(h);
};

void() searching =
{
	local float h, f;
	print("searching\n");
	// spec FTEBI-12.1
	find_files("", 32); find_files("../x", 32); find_files("/words/*", 32); find_files("words/a.txt:both.txt", 32);
	// spec FTEBI-12.2
	find_files("words/*", 32); find_files("words/*.txt", 32); find_files("words/?.TXT", 32); find_files("*/a.txt", 32); find_files("words/a.txt", 32);
	find_files("w*/m*/*", 32); find_files("words", 32); find_files("nothing*", 32);
	// spec FTEBI-12.3
	find_files("words/a.txt:words/b.txt:words/a.*", 32 + 16); find_files("words/a.txt:words/a.*", 32 + 16 + 4);
	h = search_begin("words/*.txt", 32, 1); f = search_begin("both.txt", 32 + 2, 1); line(h); line(f);
	// spec FTEBI-12.4
	quoted(search_getfilename(h, 9)); quoted(search_getfilename(h, -1)); quoted(search_getpackagename(h, 0)); quoted(search_getpackagename(f, 0));
	search_end(h); search_end(h); line(search_getsize(h)); quoted(search_getfilename(-1, 0)); line(search_begin("words/a.txt", 0, 1));
	search_end(0); search_end(f);
	h = search_begin("both.txt", 32, 1); line(search_getsize(h));
	f = search_fopen(h, 0); line(f); quoted(fgets(f)); fclose(f); line(search_fopen(h, 1)); search_end(h);
	h = search_begin("secret.cfg", 32, 1); line(search_getsize(h)); line(search_fopen(h, 0)); search_end(h);
	h = search_begin("words/more", 32, 1); line(search_getsize(h)); search_end(h);
	h = search_begin("words/*.txt", 32, 1, "vectors"); line(search_getsize(h)); search_end(h);
	h = search_begin("words/*.txt", 32 + 2, 1, "vectors"); line(search_getsize(h)); search_end(h);
};

void() test =
{
	names();
	writing();
	handles();
	places();
	mapped();
	moving();
	buffers();
	searching();
};
