// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that take memory and use pointers (FTEBI-9).
// Each builtin is found by its name (FTEBI-1.4).
void(string name, string value) cvar_set = #0;
string(float) ftos = #0;
string(int) itos = #0;
__variant*(int size) memalloc = #0;
int(__variant *dst, __variant *src, int size, optional int dstoffset, int srcoffset) memcmp = #0;
void(__variant *dst, __variant *src, int size, optional int dstoffset, int srcoffset) memcpy = #0;
void(__variant *dst, int val, int size, optional int offset) memfill8 = #0;
void(__variant *ptr) memfree = #0;
__variant(__variant *dst, float ofs) memgetval = #0;
__variant*(__variant *base, float ofs) memptradd = #0;
__variant*(void *oldptr, int newsize) memrealloc = #0;
void(__variant *dst, float ofs, __variant val) memsetval = #0;
float(string s) memstrsize = #0;
void(string text,...) print = #0;
string(string, optional string, optional string, optional string, optional string, optional string, optional string, optional string) strcat = #0;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };
void(int n) whole = { print(itos(n), "\n"); };

int numbers[4] = {10, 20, 30, 40};

void() test =
{
	cvar_set("developer", "0");
	local int *p, *q;
	local string s;
	print("memory\n");
	// FTEBI-9.1: new memory is 0
	p = memalloc(16); q = memalloc(0); whole(p[0]); whole(p[3]);
	// FTEBI-9.4: copied, filled and compared by the byte
	memcpy(p, &numbers[0], 16); whole(p[0]); whole(p[3]); whole(memcmp(p, &numbers[0], 16));
	p[1] = 21; whole(memcmp(p, &numbers[0], 16)); whole(memcmp(&numbers[0], p, 16)); whole(memcmp(p, &numbers[0], 0));
	memfill8(p, 1, 4); whole(p[0]); memfill8(p, -1, 2); whole(p[0]);
	memcpy(p, memptradd(p, 4), 12); whole(p[0]); whole(p[1]); whole(p[2]); whole(p[3]);
	// FTEBI-9.6: by whole words
	whole((int)memgetval(p, 1)); memsetval(p, 2, 77i); whole(p[2]);
	// FTEBI-9.3: an offset moves what is checked but not what is used
	memcpy(p, &numbers[0], 4, 0, 8); whole(p[0]); whole(p[2]);
	memfill8(p, 0, 4, 8); whole(p[0]); whole(p[2]);
	// FTEBI-9.1: a block keeps what it has when it grows
	p[0] = 5; p = memrealloc(p, 400); whole(p[0]); whole(p[99]);
	memfree(q); memfree(p); memfree(__NULL__);
	// FTEBI-9.7
	line(memstrsize("h\xc3\xa9llo")); line(memstrsize(""));
	cvar_set("developer", "1");
	memfree(q);
	q = memrealloc(q, 4);
	p = memalloc(-1); p = memalloc(0x01000001i);
	memcpy(__NULL__, &numbers[0], 4); memcpy(&numbers[0], __NULL__, 4); memcpy(&numbers[0], &numbers[1], -1);
	memcmp(__NULL__, &numbers[0], 4); memcmp(&numbers[0], __NULL__, 4); memcmp(&numbers[0], &numbers[1], -1);
	memfill8(__NULL__, 0, 4); memfill8(&numbers[0], 0, -1);
	// FTEBI-9.5: whole words forward only
	p = memptradd(&numbers[0], 0); whole(p == &numbers[0]); p = memptradd(&numbers[0], 1.5); p = memptradd(&numbers[0], 2); p = memptradd(&numbers[0], -4);
	// FTEBI-9.2: a temporary string grows to hold what is written, but has no more to read
	s = strcat("abc", "def");
	memcpy((int*)s, (int*)"XYZ", 2); quoted(s);
	memcpy((int*)s, (int*)"tail", 4, 0, 6); quoted(s);
	// FTEBI-9.2: and it keeps the bytes that it has as it grows
	s = strcat("abc", "defg");
	memcpy((int*)s, (int*)s, 6, 0, 4); quoted(s);
	memcmp((int*)s, (int*)"XY", 400);
	s = strcat("abc", "defg"); print("as long\n"); memcmp((int*)s, (int*)s, 7); memcmp((int*)s, (int*)s, 8);
	// FTEBI-9.3: an offset moves what is used of a temporary string
	memfill8((int*)s, 65, 2, 3); quoted(s); memfill8((int*)s, 66, 1); quoted(s);
	memcmp(&numbers[0], &numbers[1], 4, 0, 100000000i);
	cvar_set("developer", "0");
	memgetval(__NULL__, -5);
};
