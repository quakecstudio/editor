// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// Included before each of id's files the QuakeWorld server oracle compiles. With it, rand goes
// to the VM oracle's generator (oracles/engine/rand.h, DIFF-6.2), and memcpy and strcmp to the
// functions below, defined in oracles/qwsv/qwsv.c.
//
// strcmp returns the difference of the first differing bytes, compared as unsigned, which vm.md
// VM-7.2 fixes for NE_S: QW/server/pr_exec.c's OP_NE_S stores strcmp's result
// (`c->_float = strcmp(PR_GetString(a->string), PR_GetString(b->string));`), and C fixes only
// its sign, so glibc, macOS's C library and the Windows C runtime write different numbers. Every
// other caller tests only the sign, which the byte difference keeps, as the VM oracle's
// qs_strcmp does (oracles/vm/quakedef.h).
//
// memcpy copies forward: id's QuakeWorld sends Q_memcpy to the C library's memcpy
// (QW/client/common.h, `#define Q_memcpy(d, s, c) memcpy((d), (s), (c))`), and cmd.c's
// Cbuf_Execute gives it overlapping ranges (`Q_memcpy (text, text+i, cmd_text.cursize);`), which
// C leaves undefined: id's builds ran on libraries that copy forward, as WinQuake's own Q_memcpy
// does, so the oracle copies forward on every OS. For ranges that do not overlap it is memcpy.

#ifndef QS_COMPAT_H
#define QS_COMPAT_H

#include <string.h>

#include "rand.h"

void *qs_forward_memcpy(void *dest, const void *src, size_t count);
#undef memcpy
#define memcpy qs_forward_memcpy

int qs_strcmp(const char *a, const char *b);
#undef strcmp
#define strcmp qs_strcmp

#endif
