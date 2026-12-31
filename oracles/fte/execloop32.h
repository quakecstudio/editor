// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// FTE's pr_exec.c includes this in its loop over 32-bit statements without debugging when
// SEPARATEINCLUDES is defined. The oracle always debugs, so it is never run.

#include "execloop.h"
