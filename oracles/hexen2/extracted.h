// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// What the functions cargo xtask oracles copies out of uHexen2 read at their file's scope rather
// than through a header of the server's. oracles/hexen2/hexen2.c defines them, and
// engine/hexen2/client.h declares the client's for the client:
//
// - the hunk level, which Host_ClearMemory of engine/hexen2/server/host.c frees to;
// - the client's clock and light styles, which R_AnimateLight of engine/h2shared/r_light.c reads;
// - the client's class setting and connection, which Host_Class_f of engine/hexen2/host_cmd.c
//   reads.
//
// It comes after uHexen2's quakedef.h.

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

// client.h's cactive_t, and the one field of its client_static_t that Host_Class_f reads.
typedef enum { ca_dedicated, ca_disconnected, ca_connected } cactive_t;
struct connection {
    cactive_t state;
};
extern struct connection cls;
extern cvar_t cl_playerclass;
extern const char *ClassNames[MAX_PLAYER_CLASS];
void Cmd_ForwardToServer(void);
void Listen_Class_f(void);

// h2ded's host_cmd.c has a Host_Class_f too. The listen game's, the one function copied from its
// host_cmd.c, gets a name of its own that the harness can link.
#ifdef QS_EXTRACTED_HOST_CMD
#define Host_Class_f Listen_Class_f
#define static
#endif

#endif
