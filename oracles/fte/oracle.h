// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// The FTE oracle's side of the trace writer (oracles/trace/trace.c), which names the program,
// its globals and its entities as id's VM does. FTE's names mean other things, so the host
// (fte.c), which includes FTE's own headers, sees only the functions.

#ifndef QS_FTE_ORACLE_H
#define QS_FTE_ORACLE_H

#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define QS_EXIT_TRACED 0
#define QS_EXIT_REFUSED 2
#define QS_EXIT_IO 3

typedef unsigned char byte;
typedef int qboolean;

#ifdef PROGSINT_H_INCLUDED
struct qs_program {
#else
typedef struct edict_s {
    int v;
} edict_t;
#define false 0
#define true 1
#define progs (&qs_program)
#define pr_globals qs_program.globals
// The trace's header describes id's entity values. FTE's are entity numbers (FTEVM-2.7), so this
// is only the size the fields need (TRACE-2.3).
#define pr_edict_size (qs_program.entityfields * (int)sizeof(int))
#define sv qs_program
#define QS_MAX_EDICTS qs_program.max_edicts
#define QS_FIELD_ROW qs_field_row
extern struct qs_program {
#endif
    int numglobals;
    int entityfields;
    float *globals;
    int num_edicts;
    int max_edicts;
} qs_program;

// The fields of entity `edict`, or zeros for one that does not exist yet.
int *qs_field_row(int edict);
void qs_emit_string_records(void);

qboolean qs_trace_open(const char *path);
void qs_trace_header(unsigned progs_crc, int numstrings);
void qs_trace_run(int function);
void qs_trace_step(int function, int statement, int opcode, int builtin);
void qs_trace_exit(void);
void qs_trace_error(int function, int statement, const char *message);
void qs_trace_string(int value, const char *text);
void qs_trace_frame(unsigned frame);
void qs_trace_state(unsigned frame);
qboolean qs_trace_close(void);
void qs_trace_flush_on_crash(void);

#endif
