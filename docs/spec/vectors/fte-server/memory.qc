// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that take memory and use pointers.
void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };
void(int n) whole = { print(itos(n), "\n"); };

int numbers[4] = {10, 20, 30, 40};

void() test =
{
	local int *p, *q;
	local string s;
	print("memory\n");
	// spec FTEBI-9.1: new memory is 0
	p = memalloc(16); q = memalloc(0); whole(p[0]); whole(p[3]);
	// spec FTEBI-9.4: copied, filled and compared by the byte
	memcpy(p, &numbers[0], 16); whole(p[0]); whole(p[3]); whole(memcmp(p, &numbers[0], 16));
	p[1] = 21; whole(memcmp(p, &numbers[0], 16)); whole(memcmp(&numbers[0], p, 16)); whole(memcmp(p, &numbers[0], 0));
	memfill8(p, 1, 4); whole(p[0]); memfill8(p, -1, 2); whole(p[0]);
	memcpy(p, memptradd(p, 4), 12); whole(p[0]); whole(p[1]); whole(p[2]); whole(p[3]);
	// spec FTEBI-9.6: by whole words
	whole((int)memgetval(p, 1)); memsetval(p, 2, 77i); whole(p[2]);
	// spec FTEBI-9.3: an offset moves what is checked but not what is used
	memcpy(p, &numbers[0], 4, 0, 8); whole(p[0]); whole(p[2]);
	memfill8(p, 0, 4, 8); whole(p[0]); whole(p[2]);
	// spec FTEBI-9.1: a block keeps what it has when it grows
	p[0] = 5; p = memrealloc(p, 400); whole(p[0]); whole(p[99]);
	memfree(q); memfree(p); memfree(__NULL__);
	// spec FTEBI-9.7
	line(memstrsize("h\xc3\xa9llo")); line(memstrsize(""));
	cvar_set("developer", "1");
	memfree(q);
	q = memrealloc(q, 4);
	p = memalloc(-1); p = memalloc(0x01000001i);
	memcpy(__NULL__, &numbers[0], 4); memcpy(&numbers[0], __NULL__, 4); memcpy(&numbers[0], &numbers[1], -1);
	memcmp(__NULL__, &numbers[0], 4); memcmp(&numbers[0], __NULL__, 4); memcmp(&numbers[0], &numbers[1], -1);
	memfill8(__NULL__, 0, 4); memfill8(&numbers[0], 0, -1);
	// spec FTEBI-9.5: whole words forward only
	p = memptradd(&numbers[0], 1.5); p = memptradd(&numbers[0], 2); p = memptradd(&numbers[0], -4);
	// spec FTEBI-9.2: a temporary string grows to hold what is written, but has no more to read
	s = strcat("abc", "def");
	memcpy((int*)s, (int*)"XYZ", 2); quoted(s);
	memcpy((int*)s, (int*)"tail", 4, 0, 6); quoted(s);
	memcmp((int*)s, (int*)"XY", 400);
	cvar_set("developer", "0");
	memgetval(__NULL__, -5);
};
