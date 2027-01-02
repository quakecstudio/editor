// SPDX-License-Identifier: GPL-3.0-or-later
// FTE shares a global by its slot, so both programs declare it first (spec FTEVM-24.6).
shared float in_common;
__variant(float prnum, string varname, ...) externvalue = #0;
void(string text,...) print = #0;
string(string fmt, ...) sprintf = #0;
string(string s, ...) strcat = #0;

// The program that `addons.qc` adds.

var float total = 3;
var string title = "the added";
var float autocvar_t_shown = 9;
var float autocvar_t_first = 6;
var float only_here = 11;

// A function of the first program, which this one only declares.
extern void(string text, float number) of_the_first;

void(float before) init = {
	print(sprintf("never run %g\n", before));
};

float(float more) add = {
	total += more;
	print(sprintf("%s has %g, self is %s\n", title, total, self.netname));
	return total * 2;
};

float(float more) add_quietly = {
	total += more;
	return total * 2;
};

vector(vector way, float scale) scaled = {
	return way * scale;
};

string(string first, string second) joined = {
	return strcat(first, " and ", second);
};

void() call_back = {
	of_the_first("called back", total);
	in_common += 5;
	print(sprintf("in common %g\n", in_common));
};

void() show_settings = {
	print(sprintf("added settings %g %g\n", autocvar_t_shown, autocvar_t_first));
};

void(entity e) mark = {
	e.netname = "marked";
	e.health = 77;
	entity was = self;
	self = e;
	print(sprintf("%s %g\n", self.netname, self.health));
	self = was;
};

void() look = {
	print(sprintf("current %g %g %s\n", externvalue(-1, "total"), externvalue(1, "total"), externvalue(-2, "title")));
	print(sprintf("first %g\n", externvalue(0, "only_first")));
};

void(void() callback) run_it = {
	callback();
};
