// SPDX-License-Identifier: GPL-3.0-or-later
// Digests of texts and of memory, and bytes written as text.

// Each builtin is found by its name (FTEBI-1.4).
void*(string s, __out int size) base64decode = #0;
string(const void *data, int size) base64encode = #0;
float(float caseinsensitive, string s, ...) crc16 = #0;
string(string digest, string data, ...) digest_hex = #0;
string(string digest, void *data, int length, ...) digest_ptr = #0;
string(float) ftos = #0;
string(int) itos = #0;
void*(int size) memalloc = #0;
void(string text, ...) print = #0;
float(string s, float at) str2chr = #0;
float(string text, ...) strhash = #0;
string(string text, ...) strcat = #0;
float(string s) strlen = #0;
string(string in) uri_escape = #0;
string(string in) uri_unescape = #0;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { if (s) print("[", s, "]\n"); else print("null\n"); };
void(string s) print_codes =
{
	for (float i = 0; i < strlen(s); i++)
		print(ftos(str2chr(s, i)), " ");
	print("\n");
};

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
	quoted(digest_ptr("nothing", memory, 3)); quoted(digest_ptr("MD5", memory, 2, 1i));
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
	quoted(base64encode((void *)strcat("f", "oo"), 2));
	decoded("Zm9v"); decoded("Zm8="); decoded("Zg=="); decoded("Zg"); decoded("Z"); decoded("");
	decoded("Zm9vZg==Zm9v"); decoded("\n Zm9v"); decoded("\nZ\nm9v\nZm9v"); decoded("Pz8-Pz8_"); decoded("Zm9v!!!!");
	// spec FTEBI-13.5
	quoted(uri_escape("a b/c?d=e&f~g_h-i.j%")); quoted(uri_escape("\xff\x01")); quoted(uri_escape(""));
	quoted(uri_unescape("a%20b%2fc%2FD")); quoted(uri_unescape("%4")); quoted(uri_unescape("%zz%4z%"));
	quoted(uri_unescape("+%2B"));
};

void() test =
{
	digests();
	encodings();
};
