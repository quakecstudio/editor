// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// Included before each of FTE's files: the C library's rand differs between systems, so FTE's
// calls go to the oracles' generator (oracles/engine/rand.h), and pr_exec.c calls the statement
// hook through execloop16d.h and execloop32d.h.

#ifndef QS_FTE_COMPAT_H
#define QS_FTE_COMPAT_H

#include "rand.h"

struct pubprogfuncs_s;
void qs_fte_statement(struct pubprogfuncs_s *funcs, int statement);

#endif
