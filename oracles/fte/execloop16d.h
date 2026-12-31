// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// FTE's pr_exec.c includes this in its debugging loop over 16-bit statements when
// SEPARATEINCLUDES is defined: the hook, then FTE's own loop body, unchanged. `st` is still the
// statement that ran last.

qs_fte_statement(&progfuncs->funcs, (int)(st - pr_statements16) + 1);
#include "execloop.h"
