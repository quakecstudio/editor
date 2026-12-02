// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// The QuakeWorld server oracle's own interfaces, over id's own headers (QW/server/qwsvdef.h,
// fetched by checksum): the exit codes, the engine strings the trace writer reports, and the
// trace writer it shares with the VM and engine oracles (oracles/trace/trace.c, trace.md
// TRACE-5).

#ifndef QS_ORACLE_H
#define QS_ORACLE_H

#include <stddef.h>

#include "qwsvdef.h"

// The exit codes, as the engine oracle's.
#define QS_EXIT_TRACED 0
#define QS_EXIT_REFUSED 2
#define QS_EXIT_IO 3
#define QS_EXIT_ENGINE 4

// The edicts the trace snapshots: QuakeWorld's array is MAX_EDICTS whatever the map (QW-2.1).
#define QS_MAX_EDICTS MAX_EDICTS

// Writes a string record for every string value outside the string table whose text is new
// or has changed since its last record (TRACE-4.10).
void qs_emit_string_records(void);

// The trace writer (oracles/trace/trace.c).
qboolean qs_trace_open(const char *path);
void qs_trace_header(unsigned progs_crc, int numstrings);
void qs_trace_error(int function, int statement, const char *message);
void qs_trace_string(int value, const char *text);
void qs_trace_frame(unsigned frame);
void qs_trace_state(unsigned frame);
qboolean qs_trace_close(void);

#endif
