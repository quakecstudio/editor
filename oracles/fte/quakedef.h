// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// What StateOp, CStateOp, CWStateOp and ThinkTimeOp of FTE's server/pr_cmds.c read, in place of
// the server's own quakedef.h: `cargo xtask oracles` copies the four functions unchanged into a
// file that includes this. FTE finds each global by its name and keeps a pointer to it
// (server/progdefs.h, globalptrs_t; server/progs.h, `#define pr_global_struct *pr_global_ptrs`).

#ifndef QS_FTE_QUAKEDEF_H
#define QS_FTE_QUAKEDEF_H

#include "progtype.h"
#include "progslib.h"

#define false 0
#define true 1
#define HEXEN2

typedef struct {
    pint_t *self;
    pvec_t *time;
    pvec_t *cycle_wrapped;
} globalptrs_t;
extern globalptrs_t *pr_global_ptrs;
#define pr_global_struct *pr_global_ptrs

// The fields of id's progdefs.q1 that the functions write, at their own positions.
typedef struct {
    pvec_t before_frame[30];
    pvec_t frame;
    pvec_t before_think[13];
    func_t think;
    pvec_t before_nextthink;
    pvec_t nextthink;
    pvec_t before_weaponframe[5];
    pvec_t weaponframe;
} stdentvars_t;

// The head of qclib's edictrun_t (progsint.h), whose `fields` the server calls `v`.
typedef struct edict_s {
    enum ereftype_e ereftype;
    float freetime;
    unsigned int entnum;
    unsigned int fieldsize;
    pbool readonly;
    stdentvars_t *v;
} edict_t;
typedef edict_t wedict_t;
#define PROG_TO_WEDICT PROG_TO_EDICT_W
#define PROG_TO_EDICT_W(pf, ed) ((wedict_t *)(*pf->ProgsToEdict)(pf, ed))

typedef enum { PROG_QW, PROG_H2 } progstype_t;
extern progstype_t progstype;

// The four are static in FTE's file; the host calls them from another.
#define static

#endif
