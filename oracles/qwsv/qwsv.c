// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// The QuakeWorld server oracle's harness: id's qwsv (QW/server and the QW/client files it shares,
// compiled whole from the pinned commit with SERVERONLY, as id's makefile and qwsv.dsp build it)
// driven headless. It stands in for sys_unix.c and net_udp.c: the memory, the clock, the console,
// the command line, and the network as local clients whose input comes from a script. Each local
// client is the client's side of id's protocol as QW/client/cl_main.c, cl_parse.c, cl_input.c and
// skin.c speak it, written here; its netchan is id's own Netchan_* of net_chan.c.
//
//   qwsv-oracle [--console] <script> <trace> <signon> [<engine word>...]
//
// The script is described in oracles/README.md ("The QuakeWorld server oracle"). <signon> is
// written with one line for each command a client's packet carries to the server, the frame the
// server reads it in: `<frame> <client> <command>`, `connect` for the connection.

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "oracle.h"
#include "rand.h"

#ifdef _WIN32
// net_chan.c's Netchan_Init seeds the qport from timeGetTime on Windows.
#pragma comment(lib, "winmm.lib")
#endif

// One block holds the hunk, so the progs' strings, the strings ED_NewString makes and id's
// static string buffers are all within 32 bits of pr_strings on a 64-bit host (EDICT-13.1).
#define QS_MEMORY (64 * 1024 * 1024)
static byte qs_memory[QS_MEMORY];

static qboolean console_on;
static qboolean trace_open;
static FILE *signon_file;
static unsigned frame;

// ---- sys_unix.c's, as the server calls them ----

void Sys_Printf(char *fmt, ...) {
    if (!console_on)
        return;
    va_list args;
    va_start(args, fmt);
    vfprintf(stderr, fmt, args);
    va_end(args);
}

// SV_Error ends in `Sys_Error ("SV_Error: %s\n",string);` once it has told the clients and shut
// the server down: as the engine oracle's Host_Error, the run ends with an error record as the
// trace's last (TRACE-4.6, TRACE-4.11), blamed on the VM's function and statement only for
// PR_RunError's "Program error". Any other Sys_Error, or one before the trace opens, stops the
// engine (exit 4).
#define QS_SV_ERROR "SV_Error: "
#define QS_SV_RECURSIVE "SV_Error: recursively entered"
void Sys_Error(char *error, ...) {
    char text[1024];
    va_list args;
    va_start(args, error);
    vsnprintf(text, sizeof(text), error, args);
    va_end(args);
    size_t length = strlen(text);
    while (length > 0 && text[length - 1] == '\n')
        text[--length] = 0;
    fprintf(stderr, "qwsv-oracle: Sys_Error: %s\n", text);
    size_t prefix = strlen(QS_SV_ERROR);
    // SV_Error's own `Sys_Error ("SV_Error: recursively entered (%s)", string)` is the engine
    // failing while it handles an error, not a traced one.
    if (trace_open && strncmp(text, QS_SV_ERROR, prefix) == 0 &&
        strncmp(text, QS_SV_RECURSIVE, strlen(QS_SV_RECURSIVE)) != 0) {
        const char *message = text + prefix;
        qboolean in_qc = strcmp(message, "Program error") == 0 && pr_xfunction;
        int function = in_qc ? (int)(pr_xfunction - pr_functions) : -1;
        qs_trace_error(function, in_qc ? pr_xstatement : -1, message);
        trace_open = false;
        exit(qs_trace_close() ? QS_EXIT_TRACED : QS_EXIT_IO);
    }
    if (trace_open)
        qs_trace_close();
    exit(QS_EXIT_ENGINE);
}

void Sys_Quit(void) { exit(QS_EXIT_TRACED); }

// The clock: the host's own time, advanced by each frame, never the wall clock.
double Sys_DoubleTime(void) { return realtime; }

int Sys_FileTime(char *path) {
    FILE *f = fopen(path, "rb");
    if (!f)
        return -1;
    fclose(f);
    return 1;
}

void Sys_mkdir(char *path) { (void)path; }

void Sys_Init(void) {}

// The lines the script types at the server's console, each read once by SV_GetConsoleCommands.
#define QS_MAX_CONSOLE 32
static char console_lines[QS_MAX_CONSOLE][512];
static int console_count;
static int console_read;

char *Sys_ConsoleInput(void) {
    if (console_read >= console_count) {
        console_read = console_count = 0;
        return NULL;
    }
    return console_lines[console_read++];
}

// The forward copy compat.h sends id's memcpy to.
void *qs_forward_memcpy(void *dest, const void *src, size_t count) {
    byte *d = dest;
    const byte *s = src;
    for (size_t i = 0; i < count; i++)
        d[i] = s[i];
    return dest;
}

// compat.h's strcmp: VM-7.2's byte difference, the bytes compared as unsigned.
int qs_strcmp(const char *a, const char *b) {
    const unsigned char *x = (const unsigned char *)a;
    const unsigned char *y = (const unsigned char *)b;
    while (*x && *x == *y) {
        x++;
        y++;
    }
    return (int)*x - (int)*y;
}

#ifndef _WIN32
// id's Unix build has no stricmp of its own: the C library of its day did.
int stricmp(const char *a, const char *b) { return strcasecmp(a, b); }
#endif

// ---- the network: packets between the server and the local clients ----

netadr_t net_local_adr;
netadr_t net_from;
sizebuf_t net_message;
static byte net_message_buffer[MAX_MSGLEN + 64];

#define QS_MAX_CLIENTS MAX_CLIENTS
#define QS_MAX_PACKETS 256
#define QS_PACKET_HEADER 8

typedef struct {
    netadr_t from;
    int length;
    byte data[MAX_MSGLEN + 64];
} packet_t;

typedef struct {
    packet_t packets[QS_MAX_PACKETS];
    int count;
    int read;
} inbox_t;

static inbox_t server_inbox;
static inbox_t client_inbox[QS_MAX_CLIENTS];
// The client whose packet is being sent, while it sends.
static int sending_client = -1;

static netadr_t server_address(void) {
    netadr_t adr = {{127, 0, 0, 1}, 0, 0};
    adr.port = BigShort(PORT_SERVER);
    return adr;
}

static netadr_t client_address(int client) {
    netadr_t adr = {{127, 0, 0, 1}, 0, 0};
    adr.port = BigShort((short)(PORT_CLIENT + client));
    return adr;
}

static int client_qport(int client) { return 1000 + client; }

qboolean NET_CompareBaseAdr(netadr_t a, netadr_t b) {
    return memcmp(a.ip, b.ip, sizeof(a.ip)) == 0;
}

qboolean NET_CompareAdr(netadr_t a, netadr_t b) {
    return NET_CompareBaseAdr(a, b) && a.port == b.port;
}

char *NET_AdrToString(netadr_t a) {
    static char s[64];
    sprintf(s, "%i.%i.%i.%i:%i", a.ip[0], a.ip[1], a.ip[2], a.ip[3], (unsigned short)BigShort((short)a.port));
    return s;
}

char *NET_BaseAdrToString(netadr_t a) {
    static char s[64];
    sprintf(s, "%i.%i.%i.%i", a.ip[0], a.ip[1], a.ip[2], a.ip[3]);
    return s;
}

// Only the addresses the script's clients have are known; a name is not looked up.
qboolean NET_StringToAdr(char *s, netadr_t *a) {
    int ip[4], port = 0;
    if (sscanf(s, "%d.%d.%d.%d:%d", &ip[0], &ip[1], &ip[2], &ip[3], &port) < 4)
        return false;
    for (int i = 0; i < 4; i++)
        a->ip[i] = (byte)ip[i];
    a->port = BigShort((short)port);
    a->pad = 0;
    return true;
}

void NET_Init(int port) {
    (void)port;
    net_message.data = net_message_buffer;
    net_message.maxsize = sizeof(net_message_buffer);
    net_local_adr = server_address();
}

void NET_Shutdown(void) {}

static void deliver(inbox_t *inbox, netadr_t from, const byte *data, int length, int pad_at,
                    const byte *pad, int pad_length) {
    if (inbox->count >= QS_MAX_PACKETS) {
        fprintf(stderr, "qwsv-oracle: more than %d packets in one frame\n", QS_MAX_PACKETS);
        exit(QS_EXIT_REFUSED);
    }
    packet_t *packet = &inbox->packets[inbox->count++];
    packet->from = from;
    if (length + pad_length > (int)sizeof(packet->data)) {
        fprintf(stderr, "qwsv-oracle: a packet of %d bytes\n", length);
        exit(QS_EXIT_ENGINE);
    }
    if (pad_length) {
        memcpy(packet->data, data, (size_t)pad_at);
        memcpy(packet->data + pad_at, pad, (size_t)pad_length);
        memcpy(packet->data + pad_at + pad_length, data + pad_at, (size_t)(length - pad_at));
    } else {
        memcpy(packet->data, data, (size_t)length);
    }
    packet->length = length + pad_length;
}

static qboolean connectionless(const byte *data, int length) {
    return length >= 4 && *(const int *)data == -1;
}

// NET_SendPacket: a packet to the server comes from the client sending; one to a client goes to
// its inbox. net_chan.c is compiled with SERVERONLY, so a client's sequenced packet is given the
// qport the client's build writes after the two sequence numbers (`MSG_WriteShort (&send,
// cls.qport);`), and a sequenced packet to a client two bytes where the server's build reads one
// (`qport = MSG_ReadShort ();`), which the client's build does not.
void NET_SendPacket(int length, void *data, netadr_t to) {
    const byte *bytes = data;
    if (NET_CompareAdr(to, server_address())) {
        if (sending_client < 0) {
            fprintf(stderr, "qwsv-oracle: a packet to the server from no client\n");
            exit(QS_EXIT_ENGINE);
        }
        short qport = LittleShort((short)client_qport(sending_client));
        int pad = connectionless(bytes, length) ? 0 : (int)sizeof(qport);
        deliver(&server_inbox, client_address(sending_client), bytes, length, QS_PACKET_HEADER,
                (const byte *)&qport, pad);
        return;
    }
    for (int client = 0; client < QS_MAX_CLIENTS; client++) {
        if (NET_CompareAdr(to, client_address(client))) {
            static const byte none[2];
            int pad = connectionless(bytes, length) ? 0 : (int)sizeof(none);
            deliver(&client_inbox[client], server_address(), bytes, length, QS_PACKET_HEADER,
                    none, pad);
            return;
        }
    }
}

static qboolean take(inbox_t *inbox) {
    if (inbox->read >= inbox->count) {
        inbox->read = inbox->count = 0;
        return false;
    }
    packet_t *packet = &inbox->packets[inbox->read++];
    memcpy(net_message.data, packet->data, (size_t)packet->length);
    net_message.cursize = packet->length;
    net_from = packet->from;
    return true;
}

qboolean NET_GetPacket(void) { return take(&server_inbox); }

// ---- the local clients ----

// The steps of id's client from `connect` to `begin` (cl_main.c, cl_parse.c, skin.c).
typedef enum {
    QS_CHALLENGE,  // to send getchallenge
    QS_WAIT_CHALLENGE,
    QS_CONNECT,    // to send connect with the challenge
    QS_WAIT_CONNECTION,
    QS_SERVERDATA, // "new" sent; the serverdata's reply asks for the sounds
    QS_SOUNDLIST,
    QS_MODELLIST,
    QS_PRESPAWN,   // the signon buffers, then spawn, as the server's stufftexts say
    QS_SPAWN,      // spawn sent; the server's "skins" asks for begin
    QS_ACTIVE,
} client_step_t;

typedef struct {
    float angles[3];
    int forward, side, up;
    int buttons;
    int impulse;
} move_t;

typedef struct {
    client_step_t step;
    int challenge;
    int servercount;
    netchan_t netchan;
    usercmd_t cmds[UPDATE_BACKUP];
    int movemessages;
    // The index of the sound or model list page the client last asked for.
    int list_index;
    move_t move;
    // The reliable commands written since the netchan last took the message.
    char pending[1024];
} local_client_t;

static local_client_t clients[QS_MAX_CLIENTS];

// sv_main.c's, which no header declares.
extern cvar_t maxclients;
static int players = 1;
static double frametime = 1.0 / 72.0;

static void client_name(int client, char *name, size_t size) {
    if (client == 0)
        snprintf(name, size, "player");
    else
        snprintf(name, size, "player%d", client + 1);
}

// A clc_stringcmd on the reliable message, as `MSG_WriteByte (&cls.netchan.message,
// clc_stringcmd); MSG_WriteString (&cls.netchan.message, ...)`; false, writing nothing, when the
// message or the signon schedule's record of it has no room for it, since the netchan would
// drop an overflowed message (Netchan_Transmit's fatal_error) and the schedule would lose it.
static qboolean send_command(int client, const char *text) {
    local_client_t *cl = &clients[client];
    size_t length = strlen(text);
    size_t used = strlen(cl->pending);
    // The clc_stringcmd byte and the NUL; a newline before each command after the first.
    if (cl->netchan.message.cursize + (int)length + 2 > cl->netchan.message.maxsize ||
        used + length + 2 > sizeof(cl->pending))
        return false;
    MSG_WriteByte(&cl->netchan.message, clc_stringcmd);
    MSG_WriteString(&cl->netchan.message, (char *)text);
    snprintf(cl->pending + used, sizeof(cl->pending) - used, "%s%s", used ? "\n" : "", text);
    return true;
}

static void out_of_band(int client, const char *text) {
    sending_client = client;
    Netchan_OutOfBand(server_address(), (int)strlen(text), (byte *)text);
    sending_client = -1;
}

static void log_signon(int client, const char *text) {
    char line[1024];
    snprintf(line, sizeof(line), "%s", text);
    for (char *command = strtok(line, "\n"); command; command = strtok(NULL, "\n"))
        fprintf(signon_file, "%u %d %s\n", frame + 1, client + 1, command);
}

// CL_SendConnectPacket's text: the protocol, the qport, the challenge and the userinfo, with
// id's defaults for the userinfo settings (cl_main.c: name, topcolor, bottomcolor, rate, msg,
// noaim), the name the script's client has.
static void send_connect(int client) {
    char name[32], text[512];
    client_name(client, name, sizeof(name));
    snprintf(text, sizeof(text),
             "connect %i %i %i \"\\name\\%s\\topcolor\\0\\bottomcolor\\0\\rate\\2500\\msg\\1"
             "\\noaim\\0\"\n",
             PROTOCOL_VERSION, client_qport(client), clients[client].challenge, name);
    out_of_band(client, text);
    log_signon(client, "connect");
}

// cl_input.c's MakeChar: a move kept to the 4-unit steps the server receives.
static int make_char(int i) {
    i &= ~3;
    if (i < -127 * 4)
        i = -127 * 4;
    if (i > 127 * 4)
        i = 127 * 4;
    return i;
}

// CL_SendCmd: the move of this frame and the two before it, each delta-compressed from the one
// before, after a checksum byte over them and the loss byte, sent on the netchan with whatever
// reliable message waits.
static void send_cmd(int client) {
    local_client_t *cl = &clients[client];
    int seq_hash = cl->netchan.outgoing_sequence;
    usercmd_t *cmd = &cl->cmds[cl->netchan.outgoing_sequence & UPDATE_MASK];
    memset(cmd, 0, sizeof(*cmd));
    // CL_FinishMove: the first two moves of a level are dropped.
    if (cl->step >= QS_SOUNDLIST) {
        if (++cl->movemessages > 2) {
            // Host_Frame keeps host_frametime to 0.2 before CL_FinishMove's
            // `ms = host_frametime * 1000;` and `if (ms > 250) ms = 100;`.
            double host_frametime = frametime > 0.2 ? 0.2 : frametime;
            int ms = (int)(host_frametime * 1000);
            if (ms > 250)
                ms = 100;
            cmd->msec = (byte)ms;
            for (int i = 0; i < 3; i++)
                cmd->angles[i] =
                    ((int)(cl->move.angles[i] * 65536.0 / 360) & 65535) * (360.0 / 65536.0);
            cmd->forwardmove = (short)make_char(cl->move.forward);
            cmd->sidemove = (short)make_char(cl->move.side);
            cmd->upmove = (short)make_char(cl->move.up);
            cmd->buttons = (byte)cl->move.buttons;
            cmd->impulse = (byte)cl->move.impulse;
            cl->move.impulse = 0;
        }
    }
    byte data[128];
    sizebuf_t buf = {.data = data, .maxsize = sizeof(data)};
    MSG_WriteByte(&buf, clc_move);
    int checksum_index = buf.cursize;
    MSG_WriteByte(&buf, 0);
    MSG_WriteByte(&buf, 0); // CL_CalcNet: no packet is lost on the loopback
    usercmd_t *oldest = &cl->cmds[(cl->netchan.outgoing_sequence - 2) & UPDATE_MASK];
    usercmd_t *old = &cl->cmds[(cl->netchan.outgoing_sequence - 1) & UPDATE_MASK];
    MSG_WriteDeltaUsercmd(&buf, &nullcmd, oldest);
    MSG_WriteDeltaUsercmd(&buf, oldest, old);
    MSG_WriteDeltaUsercmd(&buf, old, cmd);
    buf.data[checksum_index] = COM_BlockSequenceCRCByte(
        buf.data + checksum_index + 1, buf.cursize - checksum_index - 1, seq_hash);
    int reliable_before = cl->netchan.reliable_length;
    sending_client = client;
    Netchan_Transmit(&cl->netchan, buf.cursize, buf.data);
    sending_client = -1;
    // The reliable message went out with this packet: the server reads its commands this frame.
    if (!reliable_before && cl->netchan.reliable_length && cl->pending[0]) {
        log_signon(client, cl->pending);
        cl->pending[0] = 0;
    }
}

// The first place `data` holds the `n` bytes of `pattern`, or NULL.
static const byte *find_bytes(const byte *data, int length, const byte *pattern, int n) {
    for (int i = 0; i + n <= length; i++)
        if (memcmp(data + i, pattern, (size_t)n) == 0)
            return data + i;
    return NULL;
}

static const byte *find(const byte *data, int length, const char *text) {
    return find_bytes(data, length, (const byte *)text, (int)strlen(text));
}

static void refuse_reply(int client, const char *what) {
    fprintf(stderr, "qwsv-oracle: client %d: %s\n", client + 1, what);
    if (trace_open)
        qs_trace_close();
    exit(QS_EXIT_ENGINE);
}

// A command the client sends in reply to the server; its few bytes always fit.
static void reply_command(int client, const char *text) {
    if (!send_command(client, text))
        refuse_reply(client, "no room on the reliable message for the reply");
}

// CL_ParseSoundlist and CL_ParseModellist, on the list the server sent from the index the
// client asked for: `svc`, that index, the names, an empty one, then the next index, 0 when the
// list is done (SV_Soundlist_f, SV_Modellist_f). -1 when the message holds no such list.
static int list_next(int client, const byte *data, int length, int svc) {
    local_client_t *cl = &clients[client];
    const byte head[2] = {(byte)svc, (byte)cl->list_index};
    const byte *list = find_bytes(data, length, head, 2);
    if (!list)
        return -1;
    length -= (int)(list - data);
    int i = 2;
    while (i < length && list[i]) {
        while (i < length && list[i])
            i++;
        i++;
    }
    if (i + 1 >= length)
        refuse_reply(client, "the server's list is cut short");
    return list[i + 1];
}

// A reliable message the server sent a client before it is in the game. id's client parses
// each message by its svc types (CL_ParseServerMessage); this one looks only for the reply to
// the client's last command, which says what it sends next, and passes over a message without
// it: what the server sends every connected client (SV_UpdateToReliableMessages copies
// sv.reliable_datagram's prints, setinfos and client updates to each), or the reply to a
// script's `cmd`.
static void read_reply(int client, const byte *data, int length) {
    local_client_t *cl = &clients[client];
    char text[128];
    switch (cl->step) {
    case QS_SERVERDATA: {
        // CL_ParseServerData: `svc_serverdata`, the protocol, then the server count.
        const byte head[5] = {svc_serverdata, PROTOCOL_VERSION & 0xff,
                              (PROTOCOL_VERSION >> 8) & 0xff, (PROTOCOL_VERSION >> 16) & 0xff,
                              (PROTOCOL_VERSION >> 24) & 0xff};
        const byte *serverdata = find_bytes(data, length, head, 5);
        if (!serverdata)
            return;
        if (serverdata + 9 > data + length)
            refuse_reply(client, "the server data is cut short");
        int servercount;
        memcpy(&servercount, serverdata + 5, sizeof(servercount));
        cl->servercount = LittleLong(servercount);
        cl->movemessages = 0;
        cl->list_index = 0;
        snprintf(text, sizeof(text), "soundlist %i %i", cl->servercount, 0);
        reply_command(client, text);
        cl->step = QS_SOUNDLIST;
        break;
    }
    case QS_SOUNDLIST: {
        int next = list_next(client, data, length, svc_soundlist);
        if (next < 0)
            return;
        snprintf(text, sizeof(text), next ? "soundlist %i %i" : "modellist %i %i",
                 cl->servercount, next);
        reply_command(client, text);
        cl->list_index = next;
        if (!next)
            cl->step = QS_MODELLIST;
        break;
    }
    case QS_MODELLIST: {
        int next = list_next(client, data, length, svc_modellist);
        if (next < 0)
            return;
        cl->list_index = next;
        if (next) {
            snprintf(text, sizeof(text), "modellist %i %i", cl->servercount, next);
        } else {
            // Mod_LoadAliasModel, as Model_NextDownload loads the models in the list's order:
            // the CRC of progs/player.mdl and progs/eyes.mdl, each a setinfo, which the server
            // computed from the same files (sv.model_player_checksum, sv.eyes_player_checksum).
            for (int m = 1; m < MAX_MODELS && sv.model_precache[m]; m++) {
                char info[64];
                if (strcmp(sv.model_precache[m], "progs/player.mdl") == 0)
                    snprintf(info, sizeof(info), "setinfo pmodel %d",
                             (int)sv.model_player_checksum);
                else if (strcmp(sv.model_precache[m], "progs/eyes.mdl") == 0)
                    snprintf(info, sizeof(info), "setinfo emodel %d",
                             (int)sv.eyes_player_checksum);
                else
                    continue;
                reply_command(client, info);
            }
            // Model_NextDownload: the map's checksum2, which the client computes from its own
            // copy of the map, the same file the server loaded.
            snprintf(text, sizeof(text), "prespawn %i 0 %i", cl->servercount,
                     sv.worldmodel->checksum2);
            cl->step = QS_PRESPAWN;
        }
        reply_command(client, text);
        break;
    }
    case QS_PRESPAWN: {
        // The server's `cmd prespawn <count> <n>` or `cmd spawn <count> 0` stufftext, which the
        // client's `cmd` forwards (SV_PreSpawn_f).
        const byte *cmd = find(data, length, "cmd prespawn ");
        if (!cmd)
            cmd = find(data, length, "cmd spawn ");
        if (!cmd)
            return;
        int start = (int)(cmd - data) + 4, end = start;
        while (end < length && data[end] && data[end] != '\n')
            end++;
        if (end - start >= (int)sizeof(text))
            refuse_reply(client, "the server's cmd stufftext is too long");
        memcpy(text, data + start, (size_t)(end - start));
        text[end - start] = 0;
        reply_command(client, text);
        if (strncmp(text, "spawn ", 6) == 0)
            cl->step = QS_SPAWN;
        break;
    }
    case QS_SPAWN:
        // Skin_NextDownload: once the skins are loaded, `begin <servercount>`.
        if (!find(data, length, "skins\n"))
            return;
        snprintf(text, sizeof(text), "begin %i", cl->servercount);
        reply_command(client, text);
        cl->step = QS_ACTIVE;
        break;
    default:
        break;
    }
}

// What the server sent each client this frame: the challenge, the connection, then the netchan's
// packets, through id's Netchan_Process.
static void receive(int client) {
    local_client_t *cl = &clients[client];
    while (take(&client_inbox[client])) {
        if (connectionless(net_message.data, net_message.cursize)) {
            byte kind = net_message.cursize > 4 ? net_message.data[4] : 0;
            if (kind == S2C_CHALLENGE && cl->step == QS_WAIT_CHALLENGE) {
                char number[32] = {0};
                int n = net_message.cursize - 5;
                if (n >= (int)sizeof(number))
                    n = sizeof(number) - 1;
                memcpy(number, net_message.data + 5, (size_t)n);
                cl->challenge = atoi(number);
                cl->step = QS_CONNECT;
            } else if (kind == S2C_CONNECTION && cl->step == QS_WAIT_CONNECTION) {
                // CL_ConnectionlessPacket: the netchan, then `new`.
                Netchan_Setup(&cl->netchan, server_address(), client_qport(client));
                reply_command(client, "new");
                cl->step = QS_SERVERDATA;
            } else if (kind == A2C_PRINT) {
                fprintf(stderr, "qwsv-oracle: client %d: the server says: %.*s\n", client + 1,
                        net_message.cursize - 5, (const char *)net_message.data + 5);
                if (trace_open)
                    qs_trace_close();
                exit(QS_EXIT_ENGINE);
            }
            continue;
        }
        if (cl->step < QS_SERVERDATA)
            continue;
        int reliable = cl->netchan.incoming_reliable_sequence;
        if (!Netchan_Process(&cl->netchan))
            continue;
        // A client not yet in the game is sent its reliable message alone (SV_SendClientMessages:
        // `Netchan_Transmit (&c->netchan, 0, NULL);`), so what follows the header is all of it.
        if (cl->netchan.incoming_reliable_sequence != reliable && cl->step != QS_ACTIVE)
            read_reply(client, net_message.data + MSG_GetReadCount(),
                       net_message.cursize - MSG_GetReadCount());
    }
}

// Each client's packets before the server frame: the connection's out-of-band steps, then, once
// connected, CL_SendCmd every frame. Each client runs a frame with each server frame, as a client
// whose cl_maxfps is the server's frame rate does; id's client keeps its rate to
// `fps = max(30.0, min(cl_maxfps.value, 72.0));` (cl_main.c, Host_Frame), so a script's
// frametime outside 1/72 to 1/30 is a cadence id's client does not run at.
static void send_all(void) {
    for (int client = 0; client < players; client++) {
        local_client_t *cl = &clients[client];
        switch (cl->step) {
        case QS_CHALLENGE:
            out_of_band(client, "getchallenge\n");
            // The server draws two random numbers for the first challenge it makes (QW-8.6).
            log_signon(client, "getchallenge");
            cl->step = QS_WAIT_CHALLENGE;
            break;
        case QS_CONNECT:
            send_connect(client);
            cl->step = QS_WAIT_CONNECTION;
            break;
        case QS_WAIT_CHALLENGE:
        case QS_WAIT_CONNECTION:
            break;
        default:
            send_cmd(client);
            break;
        }
    }
}

// ---- engine strings and their records (TRACE-4.10) ----

typedef struct {
    int value;
    char *text;
} known_string_t;

static known_string_t *known;
static size_t known_count;
static size_t known_size;

// A string value is an offset into the progs' strings or, negated, an index into the table of
// engine strings (QW-4.1); PR_GetString reads both.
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
            fprintf(stderr, "qwsv-oracle: out of memory\n");
            exit(QS_EXIT_IO);
        }
    }
    known[known_count].value = value;
    known[known_count].text = strdup(text);
    known_count++;
    qs_trace_string(value, text);
}

void qs_emit_string_records(void) {
    for (int i = 0; i < progs->numglobaldefs; i++) {
        ddef_t *def = &pr_globaldefs[i];
        if ((def->type & ~DEF_SAVEGLOBAL) == ev_string)
            emit_if_changed(((int *)pr_globals)[def->ofs]);
    }
    for (int n = 0; n < sv.num_edicts; n++) {
        edict_t *ent = EDICT_NUM(n);
        for (int i = 0; i < progs->numfielddefs; i++) {
            ddef_t *def = &pr_fielddefs[i];
            if ((def->type & ~DEF_SAVEGLOBAL) == ev_string)
                emit_if_changed(((int *)&ent->v)[def->ofs]);
        }
    }
}

// ---- the script ----

#define QS_MAX_LINE 512

static void refuse(int line, const char *why) {
    fprintf(stderr, "qwsv-oracle: script line %d: %s\n", line, why);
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

// SV_Init as sys_unix.c's main calls it, with `argv` as the command line and `+map <map>` after
// it, then the trace. The server is id's dedicated server: its memory the one block above.
static void start(int argc, char **argv, const char *map, const char *trace_path, int line) {
    // id's filesystem builds `<basedir>/<gamedir>/<name>` in buffers of MAX_OSPATH bytes, a name
    // up to MAX_QPATH, with no check (COM_InitFilesystem, COM_AddGameDirectory, COM_FindFile): a
    // longer base directory overflows them, which is undefined, so it is refused here. SV_Init
    // adds `-game qw`.
    size_t basedir = 1, gamedir = 3; // ".", and "id1"
    for (int i = 1; i + 1 < argc; i++) {
        if (strcmp(argv[i], "-basedir") == 0)
            basedir = strlen(argv[i + 1]);
        else if (strcmp(argv[i], "-game") == 0 && strlen(argv[i + 1]) > gamedir)
            gamedir = strlen(argv[i + 1]);
    }
    // The two separators and the terminating NUL.
    if (basedir + gamedir + MAX_QPATH + 3 > MAX_OSPATH)
        refuse(line, "-basedir and -game are too long for id's MAX_OSPATH buffers");
    static char *words[72];
    static char map_word[MAX_QPATH];
    if (argc + 2 > (int)(sizeof(words) / sizeof(words[0])))
        refuse(line, "too many engine words");
    for (int i = 0; i < argc; i++)
        words[i] = argv[i];
    snprintf(map_word, sizeof(map_word), "%s", map);
    words[argc++] = "+map";
    words[argc++] = map_word;
    quakeparms_t parms;
    memset(&parms, 0, sizeof(parms));
    parms.argc = argc;
    parms.argv = words;
    parms.memsize = QS_MEMORY;
    parms.membase = qs_memory;
    parms.basedir = ".";
    SV_Init(&parms);
    // SV_Map_f only prints "Can't find" for a missing map, and SV_Init then loads `start`.
    if (sv.state != ss_active || strcmp(sv.name, map) != 0)
        refuse(line, "the map did not load");
    // SVC_DirectConnect answers a client past maxclients "server is full".
    if (players > (int)maxclients.value)
        refuse(line, "more players than the server's maxclients");
    if (!qs_trace_open(trace_path)) {
        fprintf(stderr, "qwsv-oracle: %s: cannot write\n", trace_path);
        exit(QS_EXIT_IO);
    }
    trace_open = true;
    // PR_LoadProgs puts the whole file's CRC in the serverinfo's *progs.
    qs_trace_header((unsigned)atoi(Info_ValueForKey(svs.info, "*progs")), progs->numstrings);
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
    if (argc - arg < 3) {
        fprintf(stderr,
                "usage: qwsv-oracle [--console] <script> <trace> <signon> [<engine word>...]\n");
        return QS_EXIT_REFUSED;
    }
    const char *script_path = argv[arg];
    const char *trace_path = argv[arg + 1];
    const char *signon_path = argv[arg + 2];
    FILE *script = fopen(script_path, "rb");
    if (!script) {
        fprintf(stderr, "qwsv-oracle: %s: cannot open\n", script_path);
        return QS_EXIT_REFUSED;
    }
    signon_file = fopen(signon_path, "wb");
    if (!signon_file) {
        fprintf(stderr, "qwsv-oracle: %s: cannot write\n", signon_path);
        return QS_EXIT_IO;
    }

    char line[QS_MAX_LINE];
    int number = 0;
    char *engine_argv[64] = {"qwsv-oracle"};
    int engine_argc = 1;
    for (int i = arg + 3; i < argc; i++) {
        if (engine_argc >= 63) {
            fprintf(stderr, "qwsv-oracle: too many engine words\n");
            return QS_EXIT_REFUSED;
        }
        engine_argv[engine_argc++] = argv[i];
    }
    char map[MAX_QPATH] = "";
    qboolean started = false;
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
                    refuse(number, "players is a count from 1 to 32");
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
        }
        if (strncmp(line, "cmd ", 4) == 0) {
            char *rest = line + 4;
            int client = read_client(&rest, number);
            if (clients[client].step < QS_SERVERDATA)
                refuse(number, "cmd before the client is connected");
            if (!send_command(client, rest))
                refuse(number, "more cmd text before a frame than the reliable message holds");
        } else if (strncmp(line, "console ", 8) == 0) {
            if (console_count >= QS_MAX_CONSOLE)
                refuse(number, "too many console lines before a frame");
            snprintf(console_lines[console_count++], sizeof(console_lines[0]), "%s\n", line + 8);
        } else if (strncmp(line, "move ", 5) == 0) {
            char *rest = line + 5;
            int client = read_client(&rest, number);
            read_move(rest, &clients[client].move, number);
        } else if (strncmp(line, "frames ", 7) == 0) {
            int count;
            if (!read_integer(line + 7, 1, 1000000, &count))
                refuse(number, "frames is a count from 1");
            // sys_unix.c's main loop with the clients beside it: each client sends, the server
            // runs a frame of `frametime` seconds, then each client reads what came back.
            for (int i = 0; i < count; i++) {
                send_all();
                SV_Frame((float)frametime);
                for (int client = 0; client < players; client++)
                    receive(client);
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
    if (fclose(signon_file) != 0 || !qs_trace_close()) {
        fprintf(stderr, "qwsv-oracle: write failed\n");
        return QS_EXIT_IO;
    }
    return QS_EXIT_TRACED;
}
