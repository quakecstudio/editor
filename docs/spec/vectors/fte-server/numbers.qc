// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that compute.
.vector gravitydir;
.float idealpitch;
.float pitch_speed;

void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]\n"); };
void(vector v) shown = { print(vtos(v), "\n"); };
void(int n) whole = { print(itos(n), "\n"); };

void() texts =
{
	local entity e;
	print("texts\n");
	// spec FTEBI-4.1: as many digits as give the number back
	line(0); line(-0.0); line(1); line(0.1); line(-1.5); line(100000); line(16777216);
	line(123456789); line(1000000000000); line(0.333333333); line(0.0001); line(0.00001);
	line(3.14159265); line(99999.5); line(1 / 3); line(2 / 3 * 1000);
	// spec FTEBI-4.2
	shown('0 0 0'); shown('0.1 -0.25 1000000'); shown('0.0000001 1 2');
	// spec FTEBI-4.3
	line(stof("12.5abc")); line(stof("-3")); line(stof("")); line(stof("0x1F")); line(stof("'a")); line(stof(" 7"));
	line(stof("1e3")); line(stof(".5"));
	// spec FTEBI-4.4: three numbers, with or without quotes
	shown(stov("1 2 3")); shown(stov("'1 2 3'")); shown(stov("  4 5")); shown(stov("")); shown(stov("1,2,3"));
	shown(stov("'-1.5 .25 1e2'")); shown(stov("1", " 2", " 3"));
	quoted(itos(-5)); quoted(itos(2147483647));
	whole(stoi("12abc")); whole(stoi("-7")); whole(stoi("0x10")); whole(stoi(""));
	quoted(htos(255)); quoted(htos(-1));
	// spec FTEBI-4.5: hexadecimal, with or without 0x
	whole(stoh("ff")); whole(stoh("0xFF")); whole(stoh("-10")); whole(stoh("xyz")); whole(stoh("1g"));
	quoted(etos(world));
	e = self;
	quoted(etos(e));
};

void() kinds =
{
	print("kinds\n");
	whole(ftoi(3.9)); whole(ftoi(-3.9));
	line(itof(7)); line(itof(-7));
	// spec FTEBI-4.6: some of the bits
	line(itof(0x12345678, 8, 8)); line(itof(0x12345678, 0, 4)); line(itof(-1, 0, 16)); line(utof(0x12345678, 24, 8));
	line(utof(4000000000u)); line(utof(ftou(77.7)));
};

void() arithmetic =
{
	print("arithmetic\n");
	line(floor(2.7)); line(floor(-2.1)); line(ceil(2.1)); line(ceil(-2.7)); line(fabs(-4)); line(fabs(4));
	line(rint(2.5)); line(rint(-2.5)); line(rint(2.4)); line(rint(-0.4));
	line(sqrt(2)); line(pow(2, 10)); line(pow(2, 0.5));
	line(sin(0)); line(cos(0)); line(tan(0)); line(asin(0)); line(acos(1)); line(atan(0)); line(atan2(0, 1));
	line(rint(sin(1) * 1000)); line(rint(cos(1) * 1000)); line(rint(tan(1) * 1000)); line(rint(asin(0.5) * 1000));
	line(rint(acos(0.5) * 1000)); line(rint(atan(0.5) * 1000)); line(rint(atan2(1, 2) * 1000));
	line(rint(logarithm(10) * 1000)); line(rint(logarithm(8, 2) * 1000));
	line(bitshift(1, 4)); line(bitshift(256, -4)); line(bitshift(-256, -4)); line(bitshift(3.9, 1));
	line(min(2, 1)); line(min(1, 2)); line(min(5, 3, 9, 1, 7)); line(max(2, 1)); line(max(1, 2)); line(max(5, 3, 9, 1));
	line(bound(1, 5, 3)); line(bound(1, 0, 3)); line(bound(1, 2, 3)); line(bound(3, 2, 1));
	line(mod(7, 3)); line(mod(-7, 3)); line(mod(7.5, 2)); line(mod(7, -3));
};

void() directions =
{
	print("angles\n");
	// spec FTEBI-5.1: not rounded to 1 / 65536 of a turn
	line(anglemod(370)); line(anglemod(-10)); line(anglemod(0.1)); line(anglemod(360)); line(anglemod(725.5));
	// spec FTEBI-5.2: from -180 to 180
	line(anglesub(10, 350)); line(anglesub(350, 10)); line(anglesub(180, 0)); line(anglesub(0, 180)); line(anglesub(0, 181));
	line(vlen('3 4 0')); line(vhlen('3 4 12')); shown(normalize('3 4 0')); shown(normalize('0 0 0'));
	shown(crossproduct('1 0 0', '0 1 0')); shown(crossproduct('1 2 3', '4 5 6'));
	line(vectoyaw('1 0 0')); line(vectoyaw('0 1 0')); line(vectoyaw('-1 -1 0')); line(vectoyaw('0 0 1')); line(vectoyaw('3 1 0'));
	// spec FTEBI-5.3
	shown(vectoangles('1 0 0')); shown(vectoangles('0 0 1')); shown(vectoangles('0 0 -1')); shown(vectoangles('1 2 3'));
	shown(vectoangles('1 0 0', '0 0 1')); shown(vectoangles('1 0 0', '0 1 0')); shown(vectoangles('0 0 1', '1 0 0'));
	shown(vectoangles('1 1 0', '0 1 1'));
	// spec FTEBI-5.4
	vectorvectors('1 0 0'); shown(v_forward); shown(v_right); shown(v_up);
	vectorvectors('0 0 1'); shown(v_forward); shown(v_right); shown(v_up);
	vectorvectors('0 0 -1'); shown(v_forward); shown(v_right); shown(v_up);
	vectorvectors('1 2 3'); shown(v_forward); shown(v_right); shown(v_up);
};

void() turns =
{
	print("turns\n");
	makevectors('0 0 0'); shown(v_forward); shown(v_right); shown(v_up);
	makevectors('30 45 60'); shown(v_forward); shown(v_right); shown(v_up);
	// spec FTEBI-5.5
	makevectors('0 90 0'); rotatevectorsbyangle('0 90 0'); shown(v_forward); shown(v_right); shown(v_up);
	makevectors('0 0 0'); rotatevectorsbyangle('30 0 0'); shown(v_forward); shown(v_right); shown(v_up);
	makevectors('0 90 0'); rotatevectorsbyvectors('0 1 0', '1 0 0', '0 0 1'); shown(v_forward); shown(v_right); shown(v_up);
};

// spec FTEBI-5.6: self turned toward its ideal angles, at most its speed
void() steps =
{
	local entity world_itself;
	print("steps\n");
	world_itself = self;
	self = spawn();
	self.angles = '0 10 0'; self.ideal_yaw = 90; self.yaw_speed = 20;
	changeyaw(); shown(self.angles);
	self.ideal_yaw = 350; changeyaw(); shown(self.angles); changeyaw(); shown(self.angles);
	self.ideal_yaw = 5; self.yaw_speed = 360; changeyaw(); shown(self.angles);
	self.idealpitch = 45; self.pitch_speed = 10; changepitch(self); shown(self.angles);
	self.idealpitch = 0; self.pitch_speed = 90; changepitch(self); shown(self.angles);
	self.angles = '0 10 0'; self.ideal_yaw = 90; self.yaw_speed = 20;
	self.gravitydir = '0 0 -1'; changeyaw(); shown(self.angles);
	self.gravitydir = '1 0 0'; changeyaw(); shown(self.angles);
	self.gravitydir = '0 0 1'; changeyaw(); shown(self.angles);
	line(vectoyaw('1 2 3', self));
	self.gravitydir = '0 0 0';
	line(vectoyaw('1 2 3', self));
	self = world_itself;
};

// The builtin under another name: FTEQCC compiles a call of `random` to an opcode, which can give
// the first value.
float(...) drawn = #7;

// spec FTEBI-4.7: between 0 and 1 and neither
void() chances =
{
	local float i, r, bad;
	local vector v;
	print("chances\n");
	for (i = 0; i < 1000; i++)
	{
		r = drawn();
		if (r <= 0 || r >= 1)
			bad++;
		r = drawn(5);
		if (r <= 0 || r >= 5)
			bad++;
		r = drawn(-3, 4);
		if (r <= -3 || r >= 4)
			bad++;
		v = randomvec();
		if (v * v >= 1)
			bad++;
	}
	line(bad);
};

void() test =
{
	texts();
	kinds();
	arithmetic();
	directions();
	turns();
	steps();
	chances();
	// spec FTEBI-4.8, FTEBI-2.4: too few numbers end the server
	min(1);
	print("not reached\n");
};
