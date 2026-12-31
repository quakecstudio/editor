// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// What the functions cargo xtask oracles copies out of uHexen2 read at their file's scope rather
// than through a header of the server's: the hunk level, which Host_ClearMemory of
// engine/hexen2/server/host.c frees to, and the client's clock and light styles, which
// R_AnimateLight of engine/h2shared/r_light.c reads (engine/hexen2/client.h declares them for the
// client). oracles/hexen2/hexen2.c defines them. It comes after uHexen2's quakedef.h.

#ifndef QS_EXTRACTED_H
#define QS_EXTRACTED_H

extern int host_hunklevel;

// The one field of client.h's client_state_t that R_AnimateLight reads.
struct animated_client {
    double time;
};
extern struct animated_client cl;

// client.h's lightstyle_t.
typedef struct {
    int length;
    char map[MAX_STYLESTRING];
} lightstyle_t;
extern lightstyle_t cl_lightstyle[MAX_LIGHTSTYLES];
extern int d_lightstylevalue[256];
void R_AnimateLight(void);

#endif
