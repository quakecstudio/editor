// SPDX-License-Identifier: GPL-3.0-or-later
// A builtin number that FTE's server has only for a client.
void(float x) unheard_of = #300;
void() test =
{
	print("before\n");
	// spec FTEBI-1.5: the program ends with the number and the name it used
	unheard_of(1);
	print("not reached\n");
};
