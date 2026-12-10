// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// Included before each of uHexen2's files the Hexen II server oracle compiles. With it, rand
// goes to the VM oracle's generator (oracles/engine/rand.h, DIFF-6.2), a 15-bit draw, and
// RAND_MAX is that draw's 0x7fff: uHexen2 scales its draws by the C library's RAND_MAX
// (`rand() * (1.0 / RAND_MAX)`, pr_exec.c's OP_RAND0 and pr_cmds.c's PF_random), which is
// 0x7fff on Windows, where Raven built the game, and 0x7fffffff on macOS and Linux
// (hexen2.md H2-3.7, `H2_RAND_MAX`).

#ifndef QS_COMPAT_H
#define QS_COMPAT_H

#include <stdlib.h>

#include "rand.h"

#undef RAND_MAX
#define RAND_MAX 0x7fff

#endif
