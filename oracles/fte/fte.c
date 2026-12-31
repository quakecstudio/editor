// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// The FTE oracle: FTEQW's own virtual machine (engine/qclib at the pinned commit), unchanged,
// running one program and writing a trace (docs/spec/trace.md) of the globals and fields each
// statement changes. docs/spec/vectors/fte-vm/README.md describes the environment.
//
// The statements are watched through FTE's own means: with SEPARATEINCLUDES, pr_exec.c includes
// execloop16d.h and execloop32d.h in the loops it runs while profiling, and those call
// qs_fte_statement before each statement.

#include <signal.h>

#include "progsint.h"
#include "oracle.h"

// The builtins, numbers 0 to 78, and the two that do something of their own.
#define QS_NUM_BUILTINS 79
#define QS_BUILTIN_RUN 2
#define QS_BUILTIN_TEMP 3

#define QS_MAX_EDICTS 600
#define QS_MEMORY (64 << 20)

struct qs_program qs_program;

typedef struct {
    pint_t *self;
    pvec_t *time;
    pvec_t *cycle_wrapped;
} globalptrs_t;
static globalptrs_t global_ptrs;
globalptrs_t *pr_global_ptrs = &global_ptrs;
// progstype_t (quakedef.h): 0 for Quake.
int progstype;

// server/pr_cmds.c's, copied by `cargo xtask oracles`.
void ASMCALL StateOp(pubprogfuncs_t *inst, float var, func_t func);
void ASMCALL CStateOp(pubprogfuncs_t *inst, float first, float last, func_t currentfunc);
void ASMCALL CWStateOp(pubprogfuncs_t *inst, float first, float last, func_t currentfunc);
void ASMCALL ThinkTimeOp(pubprogfuncs_t *inst, struct edict_s *ed, float var);

static progfuncs_t *vm;
// Whether what FTE prints is not a warning of the current statement's.
static pbool muted;
static struct edict_s *world_edicts;
static unsigned int num_edicts;
static qboolean echo_console;
static jmp_buf catch_point;

static void die(const char *what) {
    fprintf(stderr, "fte-oracle: %s\n", what);
    exit(QS_EXIT_REFUSED);
}

// The compiler's files call these to show their progress; qcctui.c, which the oracle leaves out
// for its main, defines both empty.
void compilecb(void);
void AddSourceFile(const char *parentpath, const char *filename);
void compilecb(void) {}
void AddSourceFile(const char *parentpath, const char *filename) {
    (void)parentpath;
    (void)filename;
}

// --- The trace ---

typedef struct {
    int function;
    int statement;
    int opcode;
    int builtin;
    qboolean pending;
} run_t;

#define QS_MAX_RUNS 64
static run_t runs[QS_MAX_RUNS];
static int run_depth;

static int no_fields[65536];

int *qs_field_row(int edict) {
    if ((unsigned)edict >= vm->inst.maxedicts || !vm->inst.edicttable[edict])
        return no_fields;
    return vm->inst.edicttable[edict]->fields;
}

void qs_emit_string_records(void) {}

static void flush_step(run_t *run) {
    if (!run->pending)
        return;
    run->pending = false;
    qs_program.num_edicts = (int)num_edicts;
    qs_trace_step(run->function, run->statement, run->opcode, run->builtin);
}

// The builtin the call `op` of the function in global `a` is about to make, or -1.
static int builtin_of(unsigned op, unsigned a) {
    if (!((op >= OP_CALL0 && op <= OP_CALL8) || (op >= OP_CALL1H && op <= OP_CALL8H)))
        return -1;
    int function = ((int *)qs_program.globals)[a];
    if (function <= 0 || function >= (int)vm->inst.progstate[0].progs->numfunctions)
        return -1;
    int first = vm->inst.progstate[0].functions[function].first_statement;
    return first < 0 && -first < QS_NUM_BUILTINS ? -first : -1;
}

void qs_fte_statement(pubprogfuncs_t *funcs, int statement) {
    progstate_t *state = &vm->inst.progstate[0];
    run_t *run = &runs[run_depth - 1];
    flush_step(run);
    // A warning sets this for a debugger to stop at the next statement; there is none.
    funcs->debug_trace = DEBUG_TRACE_OFF;
    muted = false;
    run->function = (int)(vm->inst.pr_xfunction - state->functions);
    run->statement = statement;
    if (state->structtype == PST_DEFAULT) {
        dstatement16_t *st = (dstatement16_t *)state->statements + statement;
        run->opcode = st->op;
        run->builtin = builtin_of(st->op, st->a);
    } else {
        dstatement32_t *st = (dstatement32_t *)state->statements + statement;
        run->opcode = (int)st->op;
        run->builtin = builtin_of(st->op, st->a);
    }
    run->pending = true;
}

static void run_program(int function) {
    if (run_depth == QS_MAX_RUNS)
        die("runs nested too deeply");
    run_t *run = &runs[run_depth++];
    run->pending = false;
    run->function = function;
    run->statement = -1;
    qs_program.num_edicts = (int)num_edicts;
    qs_trace_run(function);
    vm->funcs.ExecuteProgram(&vm->funcs, (func_t)function);
    flush_step(run);
    qs_trace_exit();
    run_depth--;
}

static void VARGS fail(const char *format, ...) {
    char text[2048];
    va_list args;
    va_start(args, format);
    vsnprintf(text, sizeof(text), format, args);
    va_end(args);
    size_t length = strlen(text);
    while (length > 0 && text[length - 1] == '\n')
        text[--length] = 0;
    if (run_depth == 0)
        die(text);
    run_t *run = &runs[run_depth - 1];
    qs_program.num_edicts = (int)num_edicts;
    qs_trace_error(run->function, run->statement, text);
    run_depth = 0;
    longjmp(catch_point, 1);
}

#define QS_NO_FUNCTION "PR_ExecuteProgram: NULL function from "

static pbool starts_with(const char *text, const char *start) {
    return !strncmp(text, start, strlen(start));
}

// PR_RunWarning and PR_ExecRunWarning print their message, a whole line, with "%s"; ProgsToEdict
// and PR_ExecuteProgram theirs. The rest is stack traces and statements, which are not compared.
static int VARGS print(const char *format, ...) {
    char text[2048];
    va_list args;
    va_start(args, format);
    int length = vsnprintf(text, sizeof(text), format, args);
    va_end(args);
    pbool warning = (!strcmp(format, "%s") && length > 0 && text[strlen(text) - 1] == '\n') ||
                    starts_with(format, "Bad entity index") ||
                    starts_with(format, "PR_ExecuteProgram: ") ||
                    starts_with(format, "Bad builtin call number");
    // Each platform says in its own way where the call came from.
    if (starts_with(text, QS_NO_FUNCTION))
        strcpy(text, QS_NO_FUNCTION "exe\n");
    // What follows a warning or an error shows the globals, with another warning for each string
    // that is none.
    if (!warning)
        muted = true;
    if (run_depth > 0 && !muted && warning)
        printf("warning %s", text);
    if (echo_console)
        fputs(text, stderr);
    return length;
}

// QCEditor (common/pr_bgcmd.c) of a server with no debugger attached.
static int PDECL no_editor(pubprogfuncs_t *inst, const char *filename, int *line, int *statement,
                           int first, char *reason, pbool fatal) {
    (void)inst, (void)filename, (void)line, (void)statement, (void)first, (void)reason;
    return fatal ? DEBUG_TRACE_ABORTERROR : DEBUG_TRACE_OFF;
}

// --- The builtins (docs/spec/vectors/fte-vm/README.md) ---

static void ASMCALL builtin(pubprogfuncs_t *inst, struct globalvars_s *gvars) {
    int *globals = (int *)gvars;
    int number = runs[run_depth - 1].builtin;
    if (number == QS_BUILTIN_RUN) {
        run_t *caller = &runs[run_depth - 1];
        run_program(globals[OFS_PARM0]);
        caller->pending = true;
        return;
    }
    if (number == QS_BUILTIN_TEMP) {
        // The engine's own builtins each decide what to say of a value that is no string.
        muted = true;
        const char *text = inst->StringToNative(inst, (string_t)globals[OFS_PARM0]);
        globals[OFS_RETURN] = (int)inst->TempString(inst, text);
        return;
    }
    ((float *)globals)[OFS_RETURN] = (float)inst->callargc;
    globals[OFS_RETURN + 1] = globals[OFS_PARM0];
}

static builtin_t builtins[QS_NUM_BUILTINS];

// FTEVM-18.8: FTE's server gives BZ_Malloc, which leaves in new memory what was there before, so the
// bytes after a temporary string's text would differ from one run to the next.
static void *VARGS zeroed_memory(int size) {
    return calloc(1, (size_t)size);
}

// --- Files ---

static void *PDECL read_file(const char *name, unsigned char *(PDECL *get)(void *, size_t),
                             void *context, size_t *size, pbool source) {
    (void)source;
    FILE *file = fopen(name, "rb");
    if (!file)
        return NULL;
    fseek(file, 0, SEEK_END);
    long length = ftell(file);
    rewind(file);
    unsigned char *data = get(context, (size_t)length);
    if (!data || fread(data, 1, (size_t)length, file) != (size_t)length)
        die("cannot read the progs");
    fclose(file);
    *size = (size_t)length;
    return data;
}

// PROGS-6.1: the CRC of the whole file.
static unsigned file_crc(const char *path) {
    FILE *file = fopen(path, "rb");
    if (!file)
        die("cannot open the progs");
    unsigned crc = 0xffff;
    for (int c = fgetc(file); c != EOF; c = fgetc(file)) {
        crc ^= (unsigned)c << 8;
        for (int bit = 0; bit < 8; bit++)
            crc = (crc & 0x8000) ? ((crc << 1) ^ 0x1021) & 0xffff : (crc << 1) & 0xffff;
    }
    fclose(file);
    return crc;
}

static void on_crash(int sig) {
    qs_trace_flush_on_crash();
    fprintf(stderr, "fte-oracle: crashed with signal %d\n", sig);
    _Exit(4);
}

// --- The init file: one value or setting a line ---

static int number(const char *text) {
    char *end;
    long value = strtol(text, &end, 10);
    if (!text[0] || *end)
        die("bad number in the init file");
    return (int)value;
}

static int address_of(void *place) { return (int)((char *)place - vm->funcs.stringtable); }

static int value(char **words, int count) {
    if (count == 2 && !strcmp(words[0], "bits"))
        return (int)strtoul(words[1], NULL, 16);
    if (count == 2 && !strcmp(words[0], "entity"))
        return number(words[1]);
    if (count == 2 && !strcmp(words[0], "address"))
        return address_of((int *)qs_program.globals + number(words[1]));
    if (count == 3 && !strcmp(words[0], "pointer"))
        return address_of(qs_field_row(number(words[1])) + number(words[2]));
    die("bad value in the init file");
    return 0;
}

static int entry = 1;

static void read_init(const char *path) {
    char line[512];
    FILE *file = fopen(path, "r");
    if (!file)
        die("cannot open the init file");
    while (fgets(line, sizeof(line), file)) {
        char *words[8];
        int n = 0;
        for (char *w = strtok(line, " \r\n"); w && n < 8; w = strtok(NULL, " \r\n"))
            words[n++] = w;
        if (n == 0)
            continue;
        if (n == 2 && !strcmp(words[0], "edicts")) {
            for (int i = 1; i < number(words[1]); i++)
                vm->funcs.EntAllocIndex(&vm->funcs, (unsigned)i, false, 0);
        } else if (n == 1 && !strcmp(words[0], "loading")) {
            ((edictrun_t *)world_edicts)->readonly = false;
        } else if (n == 2 && !strcmp(words[0], "entry")) {
            entry = number(words[1]);
        } else if (n >= 4 && !strcmp(words[0], "global")) {
            ((int *)qs_program.globals)[number(words[1])] = value(words + 2, n - 2);
        } else if (n >= 5 && !strcmp(words[0], "field")) {
            qs_field_row(number(words[1]))[number(words[2])] = value(words + 3, n - 3);
        } else {
            die("unknown line in the init file");
        }
    }
    fclose(file);
}

// FTE lists the fields of a program with 32-bit statements only when the engine has registered
// some, as its server does. Registering them once the program is loaded keeps each where the
// program has it.
static void register_fields(void) {
    progstate_t *state = &vm->inst.progstate[0];
    if (state->structtype == PST_DEFAULT)
        return;
    const ddef32_t *defs = (const ddef32_t *)state->fielddefs;
    for (unsigned i = 0; i < state->progs->numfielddefs; i++)
        vm->funcs.RegisterFieldVar(&vm->funcs, defs[i].type, vm->funcs.stringtable + defs[i].s_name,
                                   (long)defs[i].ofs * 4, (long)defs[i].ofs);
}

static void *global(const char *name) {
    return vm->funcs.FindGlobal(&vm->funcs, name, 0, NULL);
}

int main(int argc, char **argv) {
    static progexterns_t ext;
    if (argc > 1 && !strcmp(argv[1], "--console")) {
        echo_console = true;
        argc--;
        argv++;
    }
    if (argc != 4) {
        fputs("usage: fte-oracle [--console] <progs.dat> <init> <trace>\n", stderr);
        return QS_EXIT_REFUSED;
    }
    signal(SIGSEGV, on_crash);
    signal(SIGILL, on_crash);
    signal(SIGFPE, on_crash);
#ifdef SIGBUS
    signal(SIGBUS, on_crash);
#endif
    for (int i = 0; i < QS_NUM_BUILTINS; i++)
        builtins[i] = builtin;
    ext.progsversion = PROGSTRUCT_VERSION;
    ext.ReadFile = read_file;
    ext.Printf = print;
    ext.DPrintf = print;
    ext.Sys_Error = fail;
    ext.Abort = fail;
    ext.useeditor = no_editor;
    ext.stateop = StateOp;
    ext.cstateop = CStateOp;
    ext.cwstateop = CWStateOp;
    ext.thinktimeop = ThinkTimeOp;
    ext.globalbuiltins = builtins;
    ext.numglobalbuiltins = QS_NUM_BUILTINS;
    ext.autocompile = PR_NOCOMPILE;
    ext.edicts = &world_edicts;
    ext.num_edicts = &num_edicts;
    ext.edictsize = sizeof(edictrun_t);
    ext.memalloc = zeroed_memory;
    ext.memfree = free;

    vm = (progfuncs_t *)InitProgs(&ext);
    // Profiling is what keeps pr_exec.c in the loops that call the hook.
    vm->funcs.Configure(&vm->funcs, QS_MEMORY, 1, true);
    if (vm->funcs.LoadProgs(&vm->funcs, argv[1]) < 0)
        die("FTE refused the progs");
    // PR_LoadProgs goes back to no program; the server switches to its own.
    PR_SwitchProgs(vm, 0);
    register_fields();
    int fields = vm->funcs.InitEnts(&vm->funcs, QS_MAX_EDICTS) / 4;
    dprograms_t *loaded = vm->inst.progstate[0].progs;
    if (fields != (int)loaded->entityfields)
        die("the last field slot needs a definition");
    qs_program.numglobals = (int)loaded->numglobals;
    qs_program.entityfields = fields;
    qs_program.globals = vm->inst.progstate[0].globals;
    qs_program.max_edicts = QS_MAX_EDICTS;
    ((edictrun_t *)world_edicts)->readonly = true;
    global_ptrs.self = global("self");
    global_ptrs.time = global("time");
    global_ptrs.cycle_wrapped = global("cycle_wrapped");
    if (!global_ptrs.self || !global_ptrs.time)
        die("the program needs self and time");
    read_init(argv[2]);

    if (!qs_trace_open(argv[3]))
        die("cannot write the trace");
    qs_program.num_edicts = (int)num_edicts;
    qs_trace_header(file_crc(argv[1]), (int)loaded->numstrings);
    if (!setjmp(catch_point))
        run_program(entry);
    return qs_trace_close() ? QS_EXIT_TRACED : QS_EXIT_IO;
}
