// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// What the functions cargo xtask oracles copies out of uHexen2's engine/hexen2/server/host.c
// read at their file's scope rather than through a header: the hunk level, which
// Host_ClearMemory frees to (oracles/hexen2/hexen2.c defines it). It comes after uHexen2's
// quakedef.h.

#ifndef QS_EXTRACTED_H
#define QS_EXTRACTED_H

extern int host_hunklevel;

#endif
