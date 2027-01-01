// SPDX-License-Identifier: GPL-3.0-or-later
// FTE's builtins that compute (FTEBI-4, FTEBI-5).
void(string s, ...) dprint = #25;
vector(vector v) normalize = #9;
float(vector v) vlen = #12;
float(vector v, optional entity e) vectoyaw = #13;
entity() spawn = #14;
string(float f) ftos = #26;
string(vector v) vtos = #27;
float(float v) rint = #36;
float(float v) fabs = #43;
void() changeyaw = #49;
vector(vector v, optional vector up) vectoangles = #51;
void(vector angles) makevectors = #1;
float(string s) call_stof = #81;
vector(string s, ...) stov = #117;
void(string name, string value) cvar_set = #72;
float(float a, float b, ...) call_min = #94;
float(float a, float b, ...) call_max = #95;
float(float low, float v, float high) bound = #96;
float(float a, float b) call_pow = #97;
float(float v, optional float base) logarithm = #0:logarithm;
float(float v) anglemod = #102;
float(float v) call_sqrt = #62;
float(float v) call_sin = #60;
float(float v) call_cos = #61;
float(float a, float b) call_mod = #245;
float(float v, float shift) call_bitshift = #218;
string(string s, ...) strcat = #115;
string(int v) itos = #260;
int(string s) stoi = #259;
string(int v) htos = #262;
int(string s) stoh = #261;
int(float v) ftoi = #0:ftoi;
float(int v, optional float shift, optional float count) itof = #0:itof;
__uint(float v) ftou = #0:ftou;
float(__uint v, optional float shift, optional float count) utof = #0:utof;
string(entity e) etos = #65;
float(float a, float b) anglesub = #0:anglesub;
vector(vector a, vector b) crossproduct = #0:crossproduct;
vector() randomvector = #91;
float(vector v) vhlen = #0:vhlen;
void(vector v) vectorvectors = #432;
void(vector angles) rotatevectorsbyangle = #235;
void(vector f, vector r, vector u) rotatevectorsbyvectors = #236;
void(entity e) changepitch = #63;
float(float v) asin = #471;
float(float v) acos = #472;
float(float v) atan = #473;
float(float a, float b) atan2 = #474;
float(float v) tan = #475;
.vector gravitydir;
.float idealpitch, pitch_speed;

void(string name, string s) text = { dprint(name, " [", s, "]\n"); };
void(string name, float n) number = { text(name, ftos(n)); };
// In thousandths, since the last bits differ from one computer to another.
float(float n) thousandth = { return rint(n * 1000); };
void(string name, float n) near = { number(name, thousandth(n)); };
void(string name, vector v) place = {
	dprint(name, " ", ftos(thousandth(v_x)), " ", ftos(thousandth(v_y)), " "); dprint(ftos(thousandth(v_z)), "\n");
};

void() written = {
	text("whole", ftos(-3)); text("zero", ftos(-0.0)); text("fraction", ftos(0.5)); text("third", ftos(1 / 3)); text("large", ftos(12345.678));
	text("no places", ftos(200000000)); text("larger", ftos(100000.0 * 100000.0)); text("small", ftos(0.000123)); text("tiny", ftos(0.0000000001 * 0.0000000001)); text("minus", ftos(-1234.5));
	cvar_set("pr_brokenfloatconvert", "1"); text("id's way", ftos(1.25)); text("id's whole", ftos(2)); cvar_set("pr_brokenfloatconvert", "0");
	text("vtos", vtos('1 -2.5 0.125')); text("itos", itos(-7i)); text("htos", htos(255i)); text("htos below 0", htos(-1i)); text("etos", etos(world));
};

void() read = {
	local string s;
	local float i;
	number("stof", call_stof(" -2.5e1x")); number("hexadecimal", call_stof("0x1F")); number("a character", call_stof("'a'")); number("no number", call_stof("abc")); number("empty", call_stof(""));
	text("stov", vtos(stov("'1 2 3'"))); text("no quotes", vtos(stov("1 2 3"))); text("two", vtos(stov("'1 2'"))); text("a word", vtos(stov("1 x 3")));
	text("joined", vtos(stov("1 ", "2 ", "3"))); text("tabs", vtos(stov("'1\t2\t 3 4'"))); text("a sign", vtos(stov("- 2 3")));
	s = " "; for (i = 0; i < 16; i = i + 1) s = strcat(s, s);
	number("the longest joined", stov(s, "      ", "1", "2") * '1 0 0');
	text("stoi", itos(stoi(" -12x"))); text("stoh", itos(stoh("ff"))); text("with 0x", itos(stoh("0xFFg"))); text("with a sign", itos(stoh("-10"))); text("no digit", itos(stoh("xyz")));
	text("only 0x", itos(stoh("0xg"))); text("too many", itos(stoh("123456789abcdef01"))); text("past 32 bits", itos(stoh("100000001")));
};

void() parts = {
	number("itof", itof(-3i)); number("bits", itof(0x1234i, 4, 8)); number("all bits", itof(-1i, 0, 32)); number("some below 0", itof(-1i, 28, 8));
	number("utof", utof(ftou(7))); number("its bits", utof(ftou(0x1234), 8, 4)); text("ftoi", itos(ftoi(-2.9)));
	number("bitshift", call_bitshift(3, 4)); number("the other way", call_bitshift(-64, -4)); number("mod", call_mod(7.5, 2)); number("mod below 0", call_mod(-7, 3)); number("mod by 0", call_mod(7, 0));
};

void() among = {
	local vector v;
	local float i, n, low, high, zero, below;
	number("min", call_min(2, 1)); number("min of more", call_min(3, 2, 5, 1)); number("max", call_max(2, 1)); number("max of more", call_max(3, 2, 5, 1));
	number("bound", bound(1, 5, 3)); number("bound below", bound(1, 0, 3)); number("bound inside", bound(1, 2, 3)); number("bound backwards", bound(3, 2, 1));
	near("pow", call_pow(2, 0.5)); near("log", logarithm(10)); number("log of base 2", rint(logarithm(8, 2))); near("sqrt", call_sqrt(2));
	near("sin", call_sin(1)); near("cos", call_cos(1)); near("tan", tan(1)); near("asin", asin(0.5)); near("acos", acos(0.5)); near("atan", atan(0.5)); near("atan2", atan2(1, -1));
	number("fabs", fabs(-2.5)); number("rint", rint(-2.5));
	low = high = 5;
	for (i = 0; i < 1000; i = i + 1) { n = vlen(randomvector()); if (n >= 1) low = 0; }
	number("inside a ball", low);
	for (i = 0; i < 1000; i = i + 1) { v = randomvector(); low = call_min(low, v_x, v_y, v_z); high = call_max(high, v_x, v_y, v_z); }
	number("from below 0", low < -0.9); number("to 1", high <= 5);
	// Which zero of two is found shows in what 1 is divided by.
	zero = 0; below = zero * -1;
	number("of two zeros", 1 / call_min(zero, below)); number("the most", 1 / call_max(zero, below));
	number("of three", 1 / call_min(zero, below, 5)); number("the most", 1 / call_max(zero, below, -5));
	number("bound of zeros", 1 / bound(zero, below, 1)); number("from above", 1 / bound(-1, below, zero));
	number("from three", 1 / bound(below, zero, 1)); number("and above", 1 / bound(-1, zero, below));
};

void() signs = {
	local entity old;
	place("a top", vectoangles('1 2 3', '3 1 -2')); makevectors('10 20 30'); rotatevectorsbyangle('40 50 60'); place("forward", v_forward); place("up", v_up);
	old = self; self = spawn();
	self.gravitydir = '1 2 3'; self.angles = '10 40 20'; self.ideal_yaw = 90; self.yaw_speed = 20; changeyaw(); place("turned", self.angles);
	self = old;
};

void() turned = {
	number("anglemod", anglemod(725.5)); number("below 0", anglemod(-10.25)); number("a turn", anglemod(360)); number("no turn", anglemod(0));
	number("anglesub", anglesub(10, 350)); number("backwards", anglesub(350, 10)); number("half", anglesub(180, 0)); number("half below", anglesub(0, 180));
	place("angles", vectoangles('1 2 3')); place("nowhere", vectoangles('0 0 0')); place("straight up", vectoangles('0 0 1')); place("straight down", vectoangles('0 0 -1')); place("along x", vectoangles('-1 0 0'));
	place("with a top", vectoangles('1 2 3', '0 0 1')); place("on its side", vectoangles('1 0 0', '0 1 0')); place("up with a top", vectoangles('0 0 1', '0 1 0')); place("down with a top", vectoangles('0 0 -1', '0 1 0'));
	place("a slanted top", vectoangles('1 2 3', '3 1 -2')); place("another", vectoangles('-3 1 -1', '0.5 -2 1'));
	place("up with a slanted top", vectoangles('0 0 1', '1 2 0')); place("down with one", vectoangles('0 0 -1', '1 2 0'));
	place("crossproduct", crossproduct('1 2 3', '4 5 6')); near("vhlen", vhlen('3 4 5')); near("vlen", vlen('1 2 2')); place("normalize", normalize('1 2 2')); place("of nothing", normalize('0 0 0'));
	vectorvectors('1 2 3'); place("forward", v_forward); place("right", v_right); place("up", v_up);
	vectorvectors('0 1 2'); place("forward", v_forward); place("right", v_right); place("up", v_up);
	vectorvectors('0 0 2'); place("forward", v_forward); place("right", v_right); place("up", v_up);
	vectorvectors('0 0 -2'); place("forward", v_forward); place("right", v_right); place("up", v_up);
	vectorvectors('0 0 0'); place("forward", v_forward); place("right", v_right); place("up", v_up);
	makevectors('10 20 30'); rotatevectorsbyangle('40 50 60'); place("forward", v_forward); place("right", v_right); place("up", v_up);
	makevectors('10 20 30'); rotatevectorsbyvectors('0 1 0', '1 0 0', '0 0 1'); place("forward", v_forward); place("right", v_right); place("up", v_up);
};

void(float ideal, float speed) turns = {
	self.ideal_yaw = ideal; self.yaw_speed = speed; changeyaw(); place("yaw", self.angles);
	self.idealpitch = ideal; self.pitch_speed = speed; changepitch(self); place("pitch", self.angles);
};

// In tenths, since these turns are rounded more than once.
void(string name, vector v) tenths = { dprint(name, " ", ftos(rint(v_x * 10)), " ", ftos(rint(v_y * 10)), " "); dprint(ftos(rint(v_z * 10)), "\n"); };
// Turns `self` every way while it falls towards `down`.
void(vector down) around = {
	local float i;
	self.gravitydir = down; self.angles = '0 40 0';
	for (i = 0; i < 360; i = i + 50) {
		self.ideal_yaw = i; self.yaw_speed = 20; changeyaw(); tenths("a step", self.angles);
		self.yaw_speed = 400; changeyaw(); tenths("whole", self.angles);
	}
	self.ideal_yaw = 170; changeyaw(); self.ideal_yaw = 10; self.yaw_speed = 30; changeyaw(); tenths("back", self.angles);
	self.yaw_speed = 400; changeyaw(); self.ideal_yaw = 300; self.yaw_speed = 30; changeyaw(); tenths("the short way", self.angles);
	number("its yaw", rint(vectoyaw('1 2 3', self)));
};

void() entities = {
	local entity old;
	old = self; self = spawn();
	self.angles = '0 0 5'; turns(90, 20); turns(350, 20); turns(350, 60); turns(170, 10); turns(200, 400); turns(200, 0); turns(190, 5); turns(20, 400); turns(200, 30); turns(20, 30); turns(50, -5);
	number("vectoyaw", vectoyaw('1 1 0')); number("of nothing", vectoyaw('0 0 1')); number("with a plain entity", vectoyaw('1 1 0', self));
	self.gravitydir = '1 0 0'; number("around a direction", vectoyaw('0 1 1', self)); number("another", vectoyaw('0 -1 0.5', self));
	self.angles = '0 0 0'; self.ideal_yaw = 90; self.yaw_speed = 20; changeyaw(); place("around it", self.angles);
	self.gravitydir = '0 0 1'; self.angles = '0 40 0'; self.ideal_yaw = 10; changeyaw(); place("upside down", self.angles); changeyaw(); place("again", self.angles);
	around('0 0 1'); around('1 2 3'); around('-3 1 0.5'); around('0 -1 0');
	self = old;
};

void() test = { written(); read(); parts(); among(); turned();
	cvar_set("r_meshroll", "-1"); signs(); cvar_set("r_meshpitch", "1"); signs(); cvar_set("r_meshroll", "5"); signs(); cvar_set("r_meshpitch", "0"); signs(); cvar_set("r_meshpitch", "-1"); cvar_set("r_meshroll", "1");
	 entities(); };
