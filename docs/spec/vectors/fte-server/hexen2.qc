// SPDX-License-Identifier: GPL-3.0-or-later
// Hexen II's builtins in a program of Quake's, and bytes for a database.
float(float first, float last) AdvanceFrame = #0;
float(float first, float last) RewindFrame = #0;
float(float first, float last) advanceweaponframe = #0;
void(entity e, float class) setclass = #0;
vector(vector factor) v_factor = #0;
vector(vector least, vector most) v_factorrange = #0;
vector(vector v, vector range) concatv = #0;
void(vector slope, entity e) matchangletoslope = #0;
void(float bit, float mode) updateinfoplaque = #0;
float(float kind, ...) starteffect = #0;
void(float ignored, float number) endeffect = #0;
string(float line) getstring = #0;

void(float n) line = { print(ftos(n), "\n"); };
void(vector v) place = { print(vtos(v), "\n"); };

void() frames =
{
	// spec FTEBI-40.2: a range that goes up, one that goes down, and one of one frame
	for (float i = 0; i < 6; i++)
	{
		float up = AdvanceFrame(3, 6);
		print(ftos(self.frame), " ", ftos(up), "\n");
	}
	for (float i = 0; i < 5; i++)
	{
		float down = AdvanceFrame(6, 4);
		print(ftos(self.frame), " ", ftos(down), "\n");
	}
	for (float i = 0; i < 5; i++)
	{
		float back = RewindFrame(9, 7);
		print(ftos(self.frame), " ", ftos(back), "\n");
	}
	for (float i = 0; i < 5; i++)
	{
		float weapon = advanceweaponframe(1, 3);
		print(ftos(self.weaponframe), " ", ftos(weapon), "\n");
	}
	for (float i = 0; i < 4; i++)
	{
		float weapon = advanceweaponframe(3, 2);
		print(ftos(self.weaponframe), " ", ftos(weapon), "\n");
	}
	self.frame = 5;
	line(AdvanceFrame(5, 5));
	line(advanceweaponframe(5, 5));
	line(self.weaponframe);
};

void() test =
{
	self = spawn();
	frames();
	// spec FTEBI-40.2: vectors along the directions of `makevectors`
	makevectors('0 90 0');
	place(v_factor('1 2 3'));
	makevectors('0 0 0');
	place(v_factor('-4 0.5 8'));
	place(v_factorrange('1 2 3', '1 2 3'));
	place(concatv('5 -50 500', '10 10 10'));
	place(concatv('5 -5 -500', '1 10 10'));
	self.angles = '0 0 0';
	matchangletoslope('0 0 1', self);
	place(self.angles);
	matchangletoslope('1 0 1', self);
	place(self.angles);
	self.angles = '0 90 0';
	matchangletoslope('1 0 1', self);
	place(self.angles);
	// spec FTEBI-40.3: a class is a client's
	setclass(self, 2);
	// spec FTEBI-40.7
	updateinfoplaque(3, 1);
	// spec FTEBI-40.5: no file of lines
	print("[", getstring(1), "]\n");
	print("[", getstring(0), "]\n");
	// spec FTEBI-40.6: the effects of Hexen II
	line(starteffect(1, '0 0 0', '8 8 8', '8 8 8', '0 0 0', 414, 300, 0.1));
	line(starteffect(43, '0 0 0', '8 8 8', 0, '0 0 0', 10));
	line(starteffect(2, '0 0 0', '0 0 0', '0 0 1', 407, 5));
	line(starteffect(2, '0 0 0', '0 0 0', '0 0 1', 408, 5));
	line(starteffect(3, '0 0 0', 100));
	line(starteffect(4, '0 0 0', '0 0 0', 0.05));
	line(starteffect(4, '0 0 0', '0 0 0', 0.5));
	line(starteffect(4, '0 0 0', '0 0 0', 0.6));
	line(starteffect(20, '0 0 0', '0 0 0', 0.2));
	line(starteffect(21, '0 0 0', '0 0 0', 0.15));
	line(starteffect(21, '0 0 0', '0 0 0', 1));
	line(starteffect(22, '0 0 0', '0 0 0', 1));
	line(starteffect(39, '0 0 0', '0 0 0', 0));
	line(starteffect(39, '0 0 0', '0 0 0', 1));
	line(starteffect(40, '0 0 0', '0 0 0', '0 0 0', '0 0 0'));
	line(starteffect(55, '0 0 0', 7, '0 0 0', 4));
	line(starteffect(62, '0 0 0', '0 0 0', 1));
	endeffect(0, 4);
	// spec FTEBI-41.2: bytes as text
	__uint8 *bytes = (__uint8*)memalloc(8i);
	bytes[0] = 65; bytes[1] = 10; bytes[2] = 250;
	print(sqlescapeblob(0, bytes, 3i), "\n");
	print(sqlescapeblob(0, bytes, 0i), "\n");
};
