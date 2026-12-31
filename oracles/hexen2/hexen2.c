// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// The Hexen II server oracle's harness: uHexen2's server (engine/hexen2's sv_*, world and
// engine/h2shared's pr_*, sv_model, common, cmd, cvar, zone and quakefs, compiled whole from the
// pinned commit as its dedicated server h2ded is built, with SERVERONLY, but for the places where
// the listen game plays differently: HEXEN2_LISTEN of xtask/src/oracles.rs) driven headless. It plays
// the host: the memory, the clock, the console, the command line, the network as local clients
// whose messages come from a script, and what the listen game does that h2ded does not. Everything
// here is this project's code; what uHexen2's server/host.c does that the server relies on is
// copied unchanged by cargo xtask oracles (the [[extract]] entries of oracles/sources.toml) or
// written out below with the function it stands in for named.
//
//   hexen2-oracle [--console] <script> <trace> [<engine word>...]
//
// The script is the engine oracle's (oracles/README.md, "The engine oracle"); this oracle is
// described in "The Hexen II server oracle". It runs in the directory cargo xtask makes for it,
// whose data1 holds copies of the install's files: uHexen2's filesystem writes its .gip files
// there, never into the install.

#include <dirent.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include "oracle.h"

#include "extracted.h"
#include "rand.h"

// One block holds the hunk. uHexen2's engine strings are indices into its own table
// (PR_SetEngineString), so nothing here needs the 32-bit reach the engine oracle's does.
#define QS_MEMORY (64 * 1024 * 1024)
static byte qs_memory[QS_MEMORY];

// ---- server/host.c's globals, as it defines them ----

static quakeparms_t parms;
quakeparms_t *host_parms = &parms;
qboolean host_initialized;
double host_frametime;
double realtime;
int host_hunklevel;
client_t *host_client;

cvar_t developer = {.name = "developer", .string = "0", .flags = CVAR_ARCHIVE};
cvar_t teamplay = {.name = "teamplay", .string = "0", .flags = CVAR_NOTIFY | CVAR_SERVERINFO};
cvar_t skill = {.name = "skill", .string = "1", .flags = CVAR_NONE};
cvar_t coop = {.name = "coop", .string = "0", .flags = CVAR_NONE};
cvar_t deathmatch = {.name = "deathmatch", .string = "0", .flags = CVAR_NONE};
cvar_t randomclass = {.name = "randomclass", .string = "0", .flags = CVAR_NONE};
cvar_t pausable = {.name = "pausable", .string = "1", .flags = CVAR_NONE};

// The listen game's, which pr_edict.c built as the listen game builds it reads: the class
// setting (cl_main.c), which picks the entities a single player's level has, and the loading
// bar, which is not drawn here.
cvar_t cl_playerclass = {.name = "_cl_playerclass", .string = "1", .flags = CVAR_ARCHIVE};
int current_loading_size;
int entity_file_size;
void D_ShowLoadingSize(void) {}

// net_main.c's, which the server reads.
cvar_t hostname = {.name = "hostname", .string = "UNNAMED", .flags = CVAR_NONE};
double net_time;
sizebuf_t net_message;
int net_activeconnections;
qboolean tcpipAvailable;
qboolean ipxAvailable;
char my_tcpip_address[NET_NAMELEN];
char my_ipx_address[NET_NAMELEN];

static qboolean console_on;
static qboolean trace_open;

// ---- the console and the errors ----

// CON_Printf: the terminal, when --console asks for it; Con_DPrintf's only with developer set.
void CON_Printf(unsigned int flags, const char *fmt, ...) {
    if (!console_on || ((flags & _PRINT_DEVEL) && !developer.integer))
        return;
    va_list args;
    va_start(args, fmt);
    vfprintf(stderr, fmt, args);
    va_end(args);
}

void Sys_PrintTerm(const char *msgtxt) {
    if (console_on)
        fputs(msgtxt, stderr);
}

// Sys_Error: uHexen2 stops. The records so far are kept.
void Sys_Error(const char *error, ...) {
    va_list args;
    va_start(args, error);
    fprintf(stderr, "hexen2-oracle: Sys_Error: ");
    vfprintf(stderr, error, args);
    fprintf(stderr, "\n");
    va_end(args);
    if (trace_open)
        qs_trace_close();
    exit(QS_EXIT_ENGINE);
}

// Host_Error: the host drops the server and goes on; here the run ends, with an error record as
// the trace's last (TRACE-4.6, TRACE-4.11), blamed on the VM's function and statement only for
// PR_RunError's "Program error", as the engine oracle's. One before the trace opens stops the
// engine (exit 4).
void Host_Error(const char *error, ...) {
    char text[1024];
    va_list args;
    va_start(args, error);
    vsnprintf(text, sizeof(text), error, args);
    va_end(args);
    size_t length = strlen(text);
    while (length > 0 && text[length - 1] == '\n')
        text[--length] = 0;
    fprintf(stderr, "hexen2-oracle: Host_Error: %s\n", text);
    if (trace_open) {
        qboolean in_qc = strcmp(text, "Program error") == 0 && pr_xfunction;
        int function = in_qc ? (int)(pr_xfunction - pr_functions) : -1;
        qs_trace_error(function, in_qc ? pr_xstatement : -1, text);
        trace_open = false;
        exit(qs_trace_close() ? QS_EXIT_TRACED : QS_EXIT_IO);
    }
    exit(QS_EXIT_ENGINE);
}

void Sys_Quit(void) { exit(QS_EXIT_TRACED); }

// The clock: the host's own time, advanced by each frame, never the wall clock.
double Sys_DoubleTime(void) { return realtime; }

// The date a saved game records: fixed, so two runs write the same.
char *Sys_DateTimeString(char *buf) {
    strcpy(buf, "01/01/2026 00:00:00");
    return buf;
}

// ---- files, as sys_unix.c keeps them, inside the oracle's own directory ----

int Sys_mkdir(const char *path, qboolean crash) {
    if (mkdir(path, 0777) == 0)
        return 0;
    struct stat st;
    if (stat(path, &st) == 0 && S_ISDIR(st.st_mode))
        return 0;
    if (crash)
        Sys_Error("Unable to create directory %s", path);
    return -1;
}

int Sys_rmdir(const char *path) { return rmdir(path); }

int Sys_unlink(const char *path) { return unlink(path); }

int Sys_FileType(const char *path) {
    struct stat st;
    if (stat(path, &st) != 0)
        return FS_ENT_NONE;
    if (S_ISDIR(st.st_mode))
        return FS_ENT_DIRECTORY;
    return FS_ENT_FILE;
}

long Sys_filesize(const char *path) {
    struct stat st;
    if (stat(path, &st) != 0)
        return -1;
    return (long)st.st_size;
}

int Sys_CopyFile(const char *frompath, const char *topath) {
    FILE *in = fopen(frompath, "rb");
    if (!in)
        return 1;
    FILE *out = fopen(topath, "wb");
    if (!out) {
        fclose(in);
        return 1;
    }
    char buffer[8192];
    size_t count;
    int error = 0;
    while ((count = fread(buffer, 1, sizeof(buffer), in)) > 0) {
        if (fwrite(buffer, 1, count, out) != count) {
            error = 1;
            break;
        }
    }
    fclose(in);
    if (fclose(out) != 0)
        error = 1;
    return error;
}

// Sys_FindFirstFile and the rest: one listing at a time, of the names that end as the
// pattern's `*.<ext>` does, the only patterns uHexen2's server passes ("*.gip").
static DIR *find_dir;
static char find_suffix[MAX_OSPATH];

const char *Sys_FindNextFile(void) {
    if (!find_dir)
        return NULL;
    struct dirent *entry;
    while ((entry = readdir(find_dir)) != NULL) {
        size_t name = strlen(entry->d_name), suffix = strlen(find_suffix);
        if (name >= suffix && strcasecmp(entry->d_name + name - suffix, find_suffix) == 0)
            return entry->d_name;
    }
    return NULL;
}

const char *Sys_FindFirstFile(const char *path, const char *pattern) {
    if (find_dir)
        Sys_Error("Sys_FindFirstFile without FindClose");
    if (pattern[0] != '*')
        Sys_Error("Sys_FindFirstFile: pattern %s is not *<suffix>", pattern);
    q_strlcpy(find_suffix, pattern + 1, sizeof(find_suffix));
    find_dir = opendir(path);
    return Sys_FindNextFile();
}

void Sys_FindClose(void) {
    if (find_dir)
        closedir(find_dir);
    find_dir = NULL;
}

// ---- the network: local clients, whose messages the script gives ----

struct qsocket_s {
    char address[NET_NAMELEN];
};

static struct qsocket_s client_sockets[MAX_CLIENTS];
static int players = 1;
static int clients_offered;
#define QS_MAX_MESSAGES 64
static sizebuf_t outgoing[MAX_CLIENTS][QS_MAX_MESSAGES];
static byte outgoing_data[MAX_CLIENTS][QS_MAX_MESSAGES][MAX_MSGLEN];
static int outgoing_count[MAX_CLIENTS];
static int outgoing_read[MAX_CLIENTS];

// NET_CheckNewConnections: each client connects once, in the first frame, in order.
struct qsocket_s *NET_CheckNewConnections(void) {
    if (clients_offered >= players)
        return NULL;
    struct qsocket_s *socket = &client_sockets[clients_offered++];
    strcpy(socket->address, "local");
    return socket;
}

const char *NET_QSocketGetAddressString(const struct qsocket_s *sock) { return sock->address; }

double NET_QSocketGetTime(const struct qsocket_s *sock) {
    (void)sock;
    return net_time;
}

static int client_of(const struct qsocket_s *sock) { return (int)(sock - client_sockets); }

// NET_GetMessage: each message a client queued, once, then "nothing more this frame".
int NET_GetMessage(struct qsocket_s *sock) {
    int client = client_of(sock);
    if (outgoing_read[client] >= outgoing_count[client])
        return 0;
    sizebuf_t *message = &outgoing[client][outgoing_read[client]++];
    SZ_Clear(&net_message);
    SZ_Write(&net_message, message->data, message->cursize);
    MSG_BeginReading();
    return 1;
}

// What the server sends the clients is not read: the trace is of the server's state.
int NET_SendMessage(struct qsocket_s *sock, sizebuf_t *data) {
    (void)sock;
    (void)data;
    return 1;
}

int NET_SendUnreliableMessage(struct qsocket_s *sock, sizebuf_t *data) {
    (void)sock;
    (void)data;
    return 1;
}

int NET_SendToAll(sizebuf_t *data, double blocktime) {
    (void)data;
    (void)blocktime;
    return 0;
}

qboolean NET_CanSendMessage(struct qsocket_s *sock) {
    (void)sock;
    return true;
}

void NET_Close(struct qsocket_s *sock) { (void)sock; }

static sizebuf_t *new_message(int client) {
    if (outgoing_count[client] >= QS_MAX_MESSAGES) {
        fprintf(stderr, "hexen2-oracle: more than %d messages in one frame\n", QS_MAX_MESSAGES);
        exit(QS_EXIT_REFUSED);
    }
    sizebuf_t *message = &outgoing[client][outgoing_count[client]];
    message->data = outgoing_data[client][outgoing_count[client]];
    message->maxsize = MAX_MSGLEN;
    message->cursize = 0;
    message->allowoverflow = false;
    message->overflowed = false;
    outgoing_count[client]++;
    return message;
}

// A clc_stringcmd, as a client forwards a console command (Cmd_ForwardToServer).
static void send_command(int client, const char *text) {
    sizebuf_t *message = new_message(client);
    MSG_WriteByte(message, clc_stringcmd);
    MSG_WriteString(message, text);
}

// ---- the listen game's `playerclass`, whose console side h2ded's leaves out ----

struct connection cls;

// menu.c's.
const char *ClassNames[MAX_PLAYER_CLASS] = {"Paladin", "Crusader", "Necromancer", "Assassin",
                                            "Demoness"};

// cl_cmd.c's: the command the console ran, sent as the first client's.
void Cmd_ForwardToServer(void) {
    char text[1024];
    snprintf(text, sizeof(text), "%s%s%s", Cmd_Argv(0), Cmd_Argc() > 1 ? " " : "",
             Cmd_Argc() > 1 ? Cmd_Args() : "");
    send_command(0, text);
}

typedef struct {
    float angles[3];
    int forward, side, up;
    int buttons;
    int impulse;
} move_t;

// The move CL_SendMove writes each frame once the client is in the game: the time, the three
// view angles, the three moves, the buttons, the impulse and the light level, which a
// script's client sends as 0. clc_frame, which follows it, sets only the client's
// acknowledgement of the entity frames, which the trace does not hold.
static void send_move(int client, const move_t *move) {
    sizebuf_t *message = new_message(client);
    MSG_WriteByte(message, clc_move);
    MSG_WriteFloat(message, (float)realtime);
    for (int i = 0; i < 3; i++)
        MSG_WriteAngle(message, move->angles[i]);
    MSG_WriteShort(message, move->forward);
    MSG_WriteShort(message, move->side);
    MSG_WriteShort(message, move->up);
    MSG_WriteByte(message, move->buttons);
    MSG_WriteByte(message, move->impulse);
    MSG_WriteByte(message, 0);
}

// ---- engine strings and their records (TRACE-4.10) ----

typedef struct {
    int value;
    char *text;
} known_string_t;

static known_string_t *known;
static size_t known_count;
static size_t known_size;

// A value outside the progs' string table is one of uHexen2's own strings (PR_SetEngineString),
// whose text PR_GetString gives.
static void emit_if_changed(int value) {
    if (value >= 0 && value < progs->numstrings)
        return;
    const char *text = PR_GetString(value);
    for (size_t i = 0; i < known_count; i++) {
        if (known[i].value == value) {
            if (strcmp(known[i].text, text) == 0)
                return;
            free(known[i].text);
            known[i].text = strdup(text);
            qs_trace_string(value, text);
            return;
        }
    }
    if (known_count == known_size) {
        known_size = known_size ? known_size * 2 : 64;
        known = realloc(known, known_size * sizeof(*known));
        if (!known) {
            fprintf(stderr, "hexen2-oracle: out of memory\n");
            exit(QS_EXIT_IO);
        }
    }
    known[known_count].value = value;
    known[known_count].text = strdup(text);
    known_count++;
    qs_trace_string(value, text);
}

// Definition `index` of the table at `offset` in the progs as loaded: its type and offset, read
// in the file's own form, version 6's 8-byte ddef_v6_t or version 7's 12-byte ddef_v7_t
// (common/pr_comp.h); pr_edict.c keeps its converted tables static.
static void definition(int offset, int index, int *type, int *ofs) {
    const byte *table = (const byte *)progs + offset;
    if (progs->version == PROG_VERSION_V6) {
        const ddef_v6_t *def = &((const ddef_v6_t *)table)[index];
        *type = def->type;
        *ofs = def->ofs;
    } else {
        const ddef_v7_t *def = &((const ddef_v7_t *)table)[index];
        *type = def->type;
        *ofs = def->ofs;
    }
}

void qs_emit_string_records(void) {
    int type, ofs;
    for (int i = 0; i < progs->numglobaldefs; i++) {
        definition(progs->ofs_globaldefs, i, &type, &ofs);
        if ((type & ~DEF_SAVEGLOBAL) == ev_string)
            emit_if_changed(((int *)pr_globals)[ofs]);
    }
    for (int n = 0; n < sv.num_edicts; n++) {
        edict_t *ent = EDICT_NUM(n);
        for (int i = 0; i < progs->numfielddefs; i++) {
            definition(progs->ofs_fielddefs, i, &type, &ofs);
            if ((type & ~DEF_SAVEGLOBAL) == ev_string)
                emit_if_changed(((int *)&ent->v)[ofs]);
        }
    }
}

// ---- the listen game's model loading, which h2ded leaves out ----

// The listen game loads every model it precaches (`sv.models[i] = Mod_ForName (s, true);`
// under `#ifndef SERVERONLY` in pr_cmds.c), through gl_model.c, and setmodel and
// setpuzzlemodel size an entity by its bounds; h2ded skips the load, and so sizes an alias
// model's entity to nothing (hexen2.md H2-10.5). The oracle plays the listen game: each builtin
// that adds a model to the list is wrapped to load it as the listen game does. A BSP goes
// through sv_model.c's Mod_ForName, uHexen2's own brush loader; an alias model and a sprite
// get the bounds gl_model.c gives them, read here from the file.

static builtin_t wrapped[256];
static const builtin_t *original_builtins;

// The builtin `number` as uHexen2 has it, unwrapped.
static void original_builtin(int number) { original_builtins[number](); }

// The little-endian 32-bit word at `offset` of a file of `size` bytes, or the load fails.
static int file_word(const byte *data, int size, int offset, const char *name) {
    if (offset < 0 || offset > size - 4)
        Host_Error("Mod_LoadModel: %s is too short", name);
    return (int)((unsigned)data[offset] | ((unsigned)data[offset + 1] << 8) |
                 ((unsigned)data[offset + 2] << 16) | ((unsigned)data[offset + 3] << 24));
}

static float file_float(const byte *data, int size, int offset, const char *name) {
    int bits = file_word(data, size, offset, name);
    float value;
    memcpy(&value, &bits, sizeof(value));
    return value;
}

// mdl_t's offsets (common/genmodel.h): scale, scale_origin, numskins, skinwidth, skinheight,
// numverts, numtris, numframes; the header is 84 bytes.
#define MDL_SCALE 8
#define MDL_ORIGIN 20
#define MDL_NUMSKINS 48
#define MDL_SKINWIDTH 52
#define MDL_SKINHEIGHT 56
#define MDL_NUMVERTS 60
#define MDL_NUMTRIS 64
#define MDL_NUMFRAMES 68
#define MDL_HEADER 84

// gl_model.c's Mod_LoadAliasModel's bounds: every vertex of every pose, a group's frames
// included, through R_AliasTransformVector, from 32768 and -32768, widened by 10.
static void alias_bounds(const byte *data, int size, const char *name, vec3_t mins, vec3_t maxs) {
    if (file_word(data, size, 4, name) != ALIAS_VERSION)
        Host_Error("%s has wrong version number", name);
    vec3_t scale, origin;
    for (int i = 0; i < 3; i++) {
        scale[i] = file_float(data, size, MDL_SCALE + 4 * i, name);
        origin[i] = file_float(data, size, MDL_ORIGIN + 4 * i, name);
    }
    int numskins = file_word(data, size, MDL_NUMSKINS, name);
    int skin = file_word(data, size, MDL_SKINWIDTH, name) * file_word(data, size, MDL_SKINHEIGHT, name);
    int numverts = file_word(data, size, MDL_NUMVERTS, name);
    int numtris = file_word(data, size, MDL_NUMTRIS, name);
    int numframes = file_word(data, size, MDL_NUMFRAMES, name);
    if (numskins < 1 || skin < 0 || numverts < 1 || numtris < 1 || numframes < 1)
        Host_Error("Mod_LoadAliasModel: %s has a bad header", name);
    int at = MDL_HEADER;
    for (int s = 0; s < numskins; s++) {
        int type = file_word(data, size, at, name);
        at += 4;
        if (type == ALIAS_SKIN_SINGLE) {
            at += skin;
        } else {
            int count = file_word(data, size, at, name);
            at += 4 + count * 4 + count * skin;
        }
    }
    // The texture coordinates, 12 bytes each, and the triangles, 16 bytes each.
    at += numverts * 12 + numtris * 16;
    for (int i = 0; i < 3; i++) {
        mins[i] = 32768;
        maxs[i] = -32768;
    }
    for (int f = 0; f < numframes; f++) {
        int type = file_word(data, size, at, name);
        at += 4;
        int poses = 1;
        if (type != ALIAS_SINGLE) {
            poses = file_word(data, size, at, name);
            // The group's count and bounding box, then an interval per frame.
            at += 12 + poses * 4;
        }
        for (int p = 0; p < poses; p++) {
            // A frame's bounding box and name, then its vertices.
            at += 24;
            if (at < 0 || at > size - numverts * 4)
                Host_Error("Mod_LoadAliasModel: %s is too short", name);
            for (int v = 0; v < numverts; v++) {
                const byte *vertex = data + at + v * 4;
                // R_AliasTransformVector: the diagonal of aliastransform is the scale and its
                // last column the origin, its other entries 0.
                for (int i = 0; i < 3; i++) {
                    float out = (float)vertex[i] * scale[i] + origin[i];
                    if (mins[i] > out)
                        mins[i] = out;
                    if (maxs[i] < out)
                        maxs[i] = out;
                }
            }
            at += numverts * 4;
        }
    }
    for (int i = 0; i < 3; i++) {
        mins[i] = mins[i] - 10;
        maxs[i] = maxs[i] + 10;
    }
}

// Mod_ForName as the listen game's gl_model.c answers it, for the model at `index` of the list.
static void load_model(int index) {
    const char *name = sv.model_precache[index];
    unsigned int path_id;
    byte *data = FS_LoadTempFile(name, &path_id);
    if (!data)
        Host_Error("Mod_LoadModel: %s not found", name);
    int size = fs_filesize;
    int ident = file_word(data, size, 0, name);
    if (ident != IDPOLYHEADER && ident != IDSPRITEHEADER) {
        sv.models[index] = Mod_ForName(name, true);
        return;
    }
    qmodel_t *mod = Mod_FindName(name);
    if (mod->needload != NL_PRESENT) {
        mod->path_id = path_id;
        mod->needload = NL_PRESENT;
        if (ident == IDPOLYHEADER) {
            mod->type = mod_alias;
            alias_bounds(data, size, name, mod->mins, mod->maxs);
        } else {
            // Mod_LoadSpriteModel: maxwidth and maxheight halved as integers.
            mod->type = mod_sprite;
            int width = file_word(data, size, 16, name), height = file_word(data, size, 20, name);
            mod->mins[0] = mod->mins[1] = -width / 2;
            mod->maxs[0] = mod->maxs[1] = width / 2;
            mod->mins[2] = -height / 2;
            mod->maxs[2] = height / 2;
        }
    }
    sv.models[index] = mod;
}

static int models_listed(void) {
    int count = 0;
    while (count < MAX_MODELS && sv.model_precache[count])
        count++;
    return count;
}

#define QS_PRECACHE_MODEL 20
#define QS_PRECACHE_MODEL2 75
#define QS_SETPUZZLEMODEL 87
#define QS_PRECACHE_PUZZLE_MODEL 90
#define QS_PRECACHE_MODEL3 97
#define QS_PRECACHE_MODEL4 102

// A builtin that may add a model, then the listen game's load of the model it added.
static void precache_and_load(int number) {
    int before = models_listed();
    original_builtin(number);
    if (models_listed() > before)
        load_model(before);
}

static void wrap_precache_model(void) { precache_and_load(QS_PRECACHE_MODEL); }
static void wrap_precache_model2(void) { precache_and_load(QS_PRECACHE_MODEL2); }
static void wrap_precache_model3(void) { precache_and_load(QS_PRECACHE_MODEL3); }
static void wrap_precache_model4(void) { precache_and_load(QS_PRECACHE_MODEL4); }
static void wrap_precache_puzzle_model(void) { precache_and_load(QS_PRECACHE_PUZZLE_MODEL); }

// setpuzzlemodel sizes the entity by the model it adds in the same call, so the model is loaded
// into the slot it will take before the builtin runs.
static void wrap_setpuzzlemodel(void) {
    const char *name = va("models/puzzle/%s.mdl", G_STRING(OFS_PARM1));
    int count = models_listed();
    qboolean listed = false;
    for (int i = 0; i < count; i++)
        listed |= strcmp(sv.model_precache[i], name) == 0;
    if (!listed && count < MAX_MODELS) {
        // The name the builtin will list, held until it lists its own copy.
        static char pending[MAX_QPATH];
        q_strlcpy(pending, name, sizeof(pending));
        sv.model_precache[count] = pending;
        load_model(count);
        sv.model_precache[count] = NULL;
    }
    original_builtin(QS_SETPUZZLEMODEL);
}

// ---- the listen game's light styles, which only its client animates ----

struct animated_client cl;
lightstyle_t cl_lightstyle[MAX_LIGHTSTYLES];
int d_lightstylevalue[256];

#define QS_LIGHTSTYLEVALUE 71

// PF_lightstylevalue of the listen game, whose d_lightstylevalue is the client's: the value
// R_AnimateLight gives the style, from the server's own styles at the server's clock
// (hexen2.md H2-4.18). h2ded has only the values `lightstylestatic` set.
static void wrap_lightstylevalue(void) {
    int style = (int)G_FLOAT(OFS_PARM0);
    if (style < 0 || style >= MAX_LIGHTSTYLES) {
        G_FLOAT(OFS_RETURN) = 0;
        return;
    }
    const char *map = sv.lightstyles[style] ? sv.lightstyles[style] : "";
    q_strlcpy(cl_lightstyle[style].map, map, MAX_STYLESTRING);
    cl_lightstyle[style].length = (int)strlen(cl_lightstyle[style].map);
    cl.time = sv.time;
    R_AnimateLight();
    G_FLOAT(OFS_RETURN) = (int)((float)d_lightstylevalue[style] / 22.0);
}

static void wrap_builtins(void) {
    if (pr_numbuiltins > (int)(sizeof(wrapped) / sizeof(wrapped[0])))
        Sys_Error("hexen2-oracle: %d builtins", pr_numbuiltins);
    original_builtins = pr_builtins;
    for (int i = 0; i < pr_numbuiltins; i++)
        wrapped[i] = pr_builtins[i];
    wrapped[QS_PRECACHE_MODEL] = wrap_precache_model;
    wrapped[QS_PRECACHE_MODEL2] = wrap_precache_model2;
    wrapped[QS_SETPUZZLEMODEL] = wrap_setpuzzlemodel;
    wrapped[QS_PRECACHE_PUZZLE_MODEL] = wrap_precache_puzzle_model;
    wrapped[QS_PRECACHE_MODEL3] = wrap_precache_model3;
    wrapped[QS_PRECACHE_MODEL4] = wrap_precache_model4;
    wrapped[QS_LIGHTSTYLEVALUE] = wrap_lightstylevalue;
    pr_builtins = wrapped;
}

// ---- the host ----

// Host_InitLocal with the listen game's Host_FindMaxClients (engine/hexen2/host.c): one slot,
// or the slots `-listen [n]` gives, 8 for fewer than 2, at most MAX_CLIENTS, the list at least
// 4 long, and deathmatch 1 for more than one slot, else 0.
static void init_local(void) {
    // The first of a name is kept, so the listen game's replaces h2ded's.
    Cmd_AddCommand("playerclass", Listen_Class_f);
    Host_InitCommands();
    Cvar_RegisterVariable(&developer);
    Cvar_RegisterVariable(&teamplay);
    Cvar_SetCallback(&teamplay, Host_Callback_Notify);
    Cvar_RegisterVariable(&skill);
    Cvar_RegisterVariable(&coop);
    Cvar_RegisterVariable(&deathmatch);
    Cvar_RegisterVariable(&randomclass);
    Cvar_RegisterVariable(&pausable);
    Cvar_RegisterVariable(&hostname);
    Cvar_RegisterVariable(&cl_playerclass);
    svs.maxclients = 1;
    int i = COM_CheckParm("-listen");
    if (i) {
        svs.maxclients = i != com_argc - 1 ? atoi(com_argv[i + 1]) : 8;
        if (svs.maxclients < 2)
            svs.maxclients = 8;
    }
    if (svs.maxclients > MAX_CLIENTS)
        svs.maxclients = MAX_CLIENTS;
    svs.maxclientslimit = svs.maxclients < 4 ? 4 : svs.maxclients;
    svs.clients = (client_t *)Hunk_AllocName(svs.maxclientslimit * sizeof(client_t), "clients");
    Cvar_SetQuick(&deathmatch, svs.maxclients > 1 ? "1" : "0");
}

// CL_SignonReply's answers of client `client`, each in the frame after the server's signon
// message that asks for it: prespawn in frame 2; the name, Hexen II's `playerclass %i` and the
// colour in frame 3, then spawn; begin in frame 4.
static void signon_reply(int client, unsigned frame) {
    char text[64];
    switch (frame) {
    case 2:
        send_command(client, "prespawn");
        break;
    case 3:
        if (client == 0)
            snprintf(text, sizeof(text), "name \"player\"\n");
        else
            snprintf(text, sizeof(text), "name \"player%d\"\n", client + 1);
        send_command(client, text);
        snprintf(text, sizeof(text), "playerclass %i\n", cl_playerclass.integer);
        send_command(client, text);
        send_command(client, "color 0 0\n");
        send_command(client, "spawn ");
        break;
    case 4:
        send_command(client, "begin");
        break;
    default:
        break;
    }
}

// Host_ServerFrame of the listen game's host.c (the build without FPS_20), the menus closed.
static void server_frame(void) {
    *sv_globals.frametime = host_frametime;
    SV_ClearDatagram();
    SV_CheckForNewClients();
    SV_RunClients();
    if (!sv.paused)
        SV_Physics();
    SV_SendClientMessages();
}

// ---- the script ----

#define QS_MAX_LINE 512

static void refuse(int line, const char *why) {
    fprintf(stderr, "hexen2-oracle: script line %d: %s\n", line, why);
    exit(QS_EXIT_REFUSED);
}

static qboolean read_number(const char *word, double *out) {
    char *end;
    *out = strtod(word, &end);
    return end != word && *end == 0;
}

static qboolean read_integer(const char *word, long low, long high, int *out) {
    char *end;
    long value = strtol(word, &end, 10);
    if (end == word || *end != 0 || value < low || value > high)
        return false;
    *out = (int)value;
    return true;
}

// Starts the host as h2ded's Host_Init does, in the current directory, with `argv` as its
// command line, loads `map` (Host_Map_f), and opens the trace.
static void start(int argc, char **argv, const char *map, const char *trace_path, int line) {
    static char cwd[MAX_OSPATH];
    if (!getcwd(cwd, sizeof(cwd)))
        refuse(line, "no current directory");
    parms.basedir = cwd;
    parms.userdir = cwd;
    parms.argc = argc;
    parms.argv = argv;
    parms.memsize = QS_MEMORY;
    parms.membase = qs_memory;
    Memory_Init(parms.membase, parms.memsize);
    Cbuf_Init();
    Cmd_Init();
    COM_Init();
    SV_Init();
    FS_Init();
    init_local();
    PR_Init();
    Mod_Init();
    wrap_builtins();
    SZ_Init(&net_message, Hunk_AllocName(NET_MAXMESSAGE, "net_message"), NET_MAXMESSAGE);
    Hunk_AllocName(0, "-HOST_HUNKLEVEL-");
    host_hunklevel = Hunk_LowMark();
    host_initialized = true;

    // The command line's `+<command>` words, such as `+coop 1`, run before the map loads.
    Cmd_StuffCmds_f();
    Cbuf_Execute();
    char command[MAX_QPATH + 8];
    snprintf(command, sizeof(command), "map %s\n", map);
    Cbuf_AddText(command);
    Cbuf_Execute();
    if (!sv.active)
        refuse(line, "the map did not load");
    // Host_Map_f's `connect local`.
    cls.state = ca_connected;
    if (!qs_trace_open(trace_path)) {
        fprintf(stderr, "hexen2-oracle: %s: cannot write\n", trace_path);
        exit(QS_EXIT_IO);
    }
    trace_open = true;
    qs_trace_header((unsigned)pr_crc, progs->numstrings);
    // TRACE-4.12: frame 0, the state the map loaded to.
    qs_trace_state(0);
}

static int read_client(char **rest, int line) {
    if (**rest != '#')
        return 0;
    char *end;
    long n = strtol(*rest + 1, &end, 10);
    if (end == *rest + 1 || *end != ' ' || n < 1 || n > players)
        refuse(line, "#<n> names a client from 1 to the script's players");
    *rest = end + 1;
    return (int)n - 1;
}

static void read_move(char *words, move_t *move, int line) {
    char *word[8];
    int count = 0;
    for (char *w = strtok(words, " "); w; w = strtok(NULL, " ")) {
        if (count == 8)
            refuse(line, "move has eight numbers");
        word[count++] = w;
    }
    if (count != 8)
        refuse(line, "move has eight numbers: pitch yaw roll forward side up buttons impulse");
    for (int i = 0; i < 3; i++) {
        double value;
        if (!read_number(word[i], &value))
            refuse(line, "an angle is a number");
        move->angles[i] = (float)value;
    }
    if (!read_integer(word[3], -32768, 32767, &move->forward) ||
        !read_integer(word[4], -32768, 32767, &move->side) ||
        !read_integer(word[5], -32768, 32767, &move->up) ||
        !read_integer(word[6], 0, 255, &move->buttons) ||
        !read_integer(word[7], 0, 255, &move->impulse))
        refuse(line, "a move is an integer of 16 bits, a button or impulse one of 8");
}

int main(int argc, char **argv) {
    int arg = 1;
    if (arg < argc && strcmp(argv[arg], "--console") == 0) {
        console_on = true;
        arg++;
    }
    if (argc - arg < 2) {
        fprintf(stderr, "usage: hexen2-oracle [--console] <script> <trace> [<engine word>...]\n");
        return QS_EXIT_REFUSED;
    }
    const char *script_path = argv[arg];
    const char *trace_path = argv[arg + 1];
    FILE *script = fopen(script_path, "rb");
    if (!script) {
        fprintf(stderr, "hexen2-oracle: %s: cannot open\n", script_path);
        return QS_EXIT_REFUSED;
    }

    char line[QS_MAX_LINE];
    int number = 0;
    char *engine_argv[64] = {"hexen2-oracle"};
    int engine_argc = 1;
    for (int i = arg + 2; i < argc; i++) {
        if (engine_argc >= 63) {
            fprintf(stderr, "hexen2-oracle: too many engine words\n");
            return QS_EXIT_REFUSED;
        }
        engine_argv[engine_argc++] = argv[i];
    }
    char map[MAX_QPATH] = "";
    double frametime = 1.0 / 72.0;
    qboolean started = false;
    move_t moves[MAX_CLIENTS];
    memset(moves, 0, sizeof(moves));
    unsigned frame = 0;
    while (fgets(line, sizeof(line), script)) {
        number++;
        if (!strchr(line, '\n') && !feof(script))
            refuse(number, "a line of 512 bytes or more");
        line[strcspn(line, "\r\n")] = 0;
        if (line[0] == '#' || line[0] == 0)
            continue;
        if (strncmp(line, "engine ", 7) == 0 || strncmp(line, "map ", 4) == 0 ||
            strncmp(line, "frametime ", 10) == 0 || strncmp(line, "players ", 8) == 0) {
            if (started)
                refuse(number, "engine, map, frametime and players come before the frames");
            if (line[0] == 'p') {
                if (!read_integer(line + 8, 1, MAX_CLIENTS, &players))
                    refuse(number, "players is a count from 1 to MAX_CLIENTS");
            } else if (line[0] == 'e') {
                if (engine_argc >= 63)
                    refuse(number, "too many engine words");
                engine_argv[engine_argc++] = strdup(line + 7);
            } else if (line[0] == 'm') {
                if (strlen(line + 4) >= sizeof(map))
                    refuse(number, "a map name too long");
                strcpy(map, line + 4);
            } else if (!read_number(line + 10, &frametime) || frametime <= 0 || frametime > 1) {
                refuse(number, "frametime is a number of seconds above 0, at most 1");
            }
            continue;
        }
        if (!started) {
            if (!map[0])
                refuse(number, "no map line before the frames");
            start(engine_argc, engine_argv, map, trace_path, number);
            started = true;
            if (players > svs.maxclients)
                refuse(number, "players is more than the server's slots (-listen)");
        }
        if (strncmp(line, "cmd ", 4) == 0) {
            char *rest = line + 4;
            int client = read_client(&rest, number);
            send_command(client, rest);
        } else if (strncmp(line, "console ", 8) == 0) {
            Cbuf_AddText(line + 8);
            Cbuf_AddText("\n");
        } else if (strncmp(line, "move ", 5) == 0) {
            char *rest = line + 5;
            int client = read_client(&rest, number);
            read_move(rest, &moves[client], number);
        } else if (strncmp(line, "frames ", 7) == 0) {
            int count;
            if (!read_integer(line + 7, 1, 1000000, &count))
                refuse(number, "frames is a count from 1");
            // _Host_Frame's steps for a local server: rand, the time, the console, the
            // clients' moves (CL_SendCmd), the server frame.
            for (int i = 0; i < count; i++) {
                qs_rand();
                host_frametime = frametime;
                realtime += frametime;
                net_time = realtime;
                Cbuf_Execute();
                for (int client = 0; client < players; client++) {
                    signon_reply(client, frame + 1);
                    if (svs.clients[client].spawned)
                        send_move(client, &moves[client]);
                    outgoing_read[client] = 0;
                }
                server_frame();
                for (int client = 0; client < players; client++) {
                    outgoing_count[client] = 0;
                    moves[client].impulse = 0;
                }
                qs_trace_frame(++frame);
            }
        } else {
            refuse(number, "unknown line");
        }
    }
    fclose(script);
    if (!started)
        refuse(number, "no frames");
    trace_open = false;
    if (!qs_trace_close()) {
        fprintf(stderr, "hexen2-oracle: %s: write failed\n", trace_path);
        return QS_EXIT_IO;
    }
    return QS_EXIT_TRACED;
}
