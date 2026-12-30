// SPDX-License-Identifier: GPL-3.0-or-later
// Numbers and text as print, ftos and vtos write them.
void() test =
{
	print("text\n");
	print(ftos(0.5), " ", ftos(-3), " ", ftos(1000000000), "\n");
	print(vtos('1 -2.5 1024.25'), "\n");
};
