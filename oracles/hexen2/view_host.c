// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// The Hexen II view oracle's harness: uHexen2's whole engine (its software renderer, client,
// server and mixer, compiled from the pinned commit as its `h2` target is) run headless (L-124).
// It plays the system (sys_unix.c's role), the video card (vid_sdl.c's, at 320 by 240), the input
// and network drivers (none, and the loopback alone), and the sound card (a DMA buffer that
// advances by the clock and is copied out as a device would play it), as oracles/engine/
// view_host.c does for id's engine.
//
//   hexen2-view-oracle <script> <audio> [<engine word>...]
//
// The script is VIEWDIFF-1's (docs/spec/engine/view-diff.md), the one the preview host's
// --view-script plays. The view is drawn as the host draws it for the comparison: `viewsize 130`,
// `crosshair 0`, `r_drawviewmodel 0` and `con_notifytime 0`, set at each place (VIEWDIFF-7.2).
// It runs in a directory whose data1 holds copies of the install's files, since uHexen2 writes
// its level states and configuration into the game folder.

#include <dirent.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/stat.h>
#include <unistd.h>

#include "q_stdinc.h"
#include "arch_def.h"
#include "net_sys.h"
#include "quakedef.h"
#include "d_local.h"
#include "net_defs.h"
#include "net_loop.h"
#include "snd_sys.h"

#define QS_EXIT_DONE 0
#define QS_EXIT_REFUSED 2
#define QS_EXIT_IO 3
#define QS_EXIT_ENGINE 4

// One block holds the hunk, as sys_unix.c's malloc of parms.memsize does.
#define QS_MEMORY (64 * 1024 * 1024)
static byte qs_memory[QS_MEMORY];

// The clock: frames of 1/72 s, as the view oracle's. A busy wait that reads the clock in a
// frame (NET_Connect's server search, which waits 1.5 s for replies) sees it move a
// millisecond a read; a read is never behind the frame's time nor before the last read, so
// once the frames pass the reads the clock is the frame's again. Nothing drawn or simulated
// reads it (VIEWDIFF-2.7, VIEWDIFF-7.1).
#define QS_FRAME (1.0 / 72.0)
#define QS_READ_STEP 0.001
static double qs_time;
static double qs_read;

static qboolean qs_console;

// ---- sys_unix.c's role ----

qboolean isDedicated = false;
cvar_t sys_nostdout = {.name = "sys_nostdout", .string = "0", .flags = CVAR_NONE};
cvar_t sys_throttle = {.name = "sys_throttle", .string = "0.02", .flags = CVAR_ARCHIVE};

void Sys_Error(const char *error, ...) {
    va_list args;
    va_start(args, error);
    fputs("hexen2-view-oracle: Sys_Error: ", stderr);
    vfprintf(stderr, error, args);
    fputc('\n', stderr);
    va_end(args);
    exit(QS_EXIT_ENGINE);
}

void Sys_PrintTerm(const char *msgtxt) {
    if (qs_console)
        fputs(msgtxt, stderr);
}

void Sys_Quit(void) { exit(QS_EXIT_DONE); }

double Sys_DoubleTime(void) {
    double next = qs_read + QS_READ_STEP;
    qs_read = next > qs_time ? next : qs_time;
    return qs_read;
}

// The date a saved game records: fixed, so two runs write the same.
char *Sys_DateTimeString(char *buf) {
    strcpy(buf, "01/01/2026 00:00:00");
    return buf;
}

const char *Sys_ConsoleInput(void) { return NULL; }

// The script's keys (VIEWDIFF-1.5): the `key` lines in a row, pressed and let go in order at
// the next other line. A key that opens SCR_ModalMessage's prompt waits there for a key, which
// Sys_SendKeyEvents gives from the keys still to press, as a player's next key.
#define QS_KEYS 64
static int qs_keys[QS_KEYS];
static int qs_key_count;
static int qs_key_next;
static qboolean qs_pressing;

static void press(int key) {
    Key_Event(key, true);
    Key_Event(key, false);
}

void Sys_SendKeyEvents(void) {
    if (!qs_pressing)
        return;
    if (qs_key_next >= qs_key_count)
        Sys_Error("a prompt waits for a key the script does not give");
    press(qs_keys[qs_key_next++]);
}

static void press_keys(void) {
    qs_pressing = true;
    while (qs_key_next < qs_key_count)
        press(qs_keys[qs_key_next++]);
    qs_pressing = false;
    qs_key_count = qs_key_next = 0;
}

// `Key_StringToKeynum`'s names the script takes, in any case, or a letter or digit.
static int key_number(const char *name) {
    static const struct {
        const char *name;
        int key;
    } names[] = {{"enter", K_ENTER},         {"escape", K_ESCAPE},
                 {"uparrow", K_UPARROW},     {"downarrow", K_DOWNARROW},
                 {"leftarrow", K_LEFTARROW}, {"rightarrow", K_RIGHTARROW}};
    for (size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++)
        if (!strcasecmp(name, names[i].name))
            return names[i].key;
    if (name[0] && !name[1] && ((name[0] >= 'a' && name[0] <= 'z') || (name[0] >= 'A' && name[0] <= 'Z') ||
                                (name[0] >= '0' && name[0] <= '9')))
        return name[0] >= 'A' && name[0] <= 'Z' ? name[0] - 'A' + 'a' : name[0];
    return -1;
}
char *Sys_GetClipboardData(void) { return NULL; }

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
    return S_ISDIR(st.st_mode) ? FS_ENT_DIRECTORY : FS_ENT_FILE;
}

long Sys_filesize(const char *path) {
    struct stat st;
    return stat(path, &st) == 0 ? (long)st.st_size : -1;
}

// No saved game is copied: a view script plays one map.
int Sys_CopyFile(const char *frompath, const char *topath) {
    (void)frompath;
    (void)topath;
    return 1;
}

// Sys_FindFirstFile and the rest, as the Hexen II server oracle's (oracles/hexen2/hexen2.c):
// one listing at a time, of the names that end as the pattern's `*.<ext>` does, the only
// patterns uHexen2 passes ("*.gip"), so Host_RemoveGIPFiles clears the level states a run
// left in the user folder.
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

// ---- vid_sdl.c's role, at 320 by 240: square pixels at 4:3 ----

#define QS_WIDTH 320
#define QS_HEIGHT 240

viddef_t vid;
modestate_t modestate = MS_WINDOWED;
unsigned short d_8to16table[256];
byte globalcolormap[VID_GRADES * 256], lastglobalcolor = 0;
byte *lastsourcecolormap = NULL;
cvar_t _enable_mouse = {.name = "_enable_mouse", .string = "0", .flags = CVAR_ARCHIVE};
static byte vid_buffer[QS_WIDTH * QS_HEIGHT];
static byte qs_palette[768];

void VID_SetPalette(const unsigned char *palette) { memcpy(qs_palette, palette, sizeof(qs_palette)); }
void VID_ShiftPalette(const unsigned char *palette) { VID_SetPalette(palette); }

// VID_Init and VID_SetMode's mode: the screen, then VID_AllocBuffers' z-buffer and surface cache
// from the high hunk.
void VID_Init(const unsigned char *palette) {
    vid.maxwarpwidth = WARP_WIDTH;
    vid.maxwarpheight = WARP_HEIGHT;
    vid.colormap = host_colormap;
    vid.fullbright = 256 - LittleLong(*((int *)vid.colormap + 2048));
    vid.height = vid.conheight = QS_HEIGHT;
    vid.width = vid.conwidth = QS_WIDTH;
    vid.buffer = vid.conbuffer = vid.direct = vid_buffer;
    vid.rowbytes = vid.conrowbytes = QS_WIDTH;
    vid.numpages = 1;
    vid.aspect = ((float)vid.height / (float)vid.width) * (320.0 / 240.0);
    int zsize = QS_WIDTH * QS_HEIGHT * (int)sizeof(*d_pzbuffer);
    int cache = D_SurfaceCacheForRes(QS_WIDTH, QS_HEIGHT);
    d_pzbuffer = (short *)Hunk_HighAllocName(zsize + cache, "video");
    D_InitCaches((byte *)d_pzbuffer + zsize, cache);
    VID_SetPalette(palette);
    vid.recalc_refdef = 1;
}

void VID_Shutdown(void) {}
void VID_Update(vrect_t *rects) { (void)rects; }
void VID_LockBuffer(void) {}
void VID_UnlockBuffer(void) {}
void VID_HandlePause(qboolean paused) { (void)paused; }
void D_ShowLoadingSize(void) {}

// Writes the screen through the palette VID_ShiftPalette last set: what the card shows.
static qboolean write_shot(const char *path) {
    FILE *f = fopen(path, "wb");
    if (!f)
        return false;
    fprintf(f, "P6\n%d %d\n255\n", QS_WIDTH, QS_HEIGHT);
    for (int i = 0; i < QS_WIDTH * QS_HEIGHT; i++)
        fwrite(&qs_palette[vid_buffer[i] * 3], 1, 3, f);
    return fclose(f) == 0;
}

// ---- in_sdl.c's role: no mouse, no keys ----

void IN_Init(void) {}
void IN_Shutdown(void) {}
void IN_Commands(void) {}
void IN_Move(usercmd_t *cmd) { (void)cmd; }
void IN_ActivateMouse(void) {}
void IN_DeactivateMouse(void) {}

// ---- net_bsd.c's role: the loopback driver alone, no LAN driver ----

net_driver_t net_drivers[] = {{"Loopback", false, Loop_Init, Loop_Listen, Loop_SearchForHosts,
                               Loop_Connect, Loop_CheckNewConnections, Loop_GetMessage,
                               Loop_SendMessage, Loop_SendUnreliableMessage, Loop_CanSendMessage,
                               Loop_CanSendUnreliableMessage, Loop_Close, Loop_Shutdown}};
const int net_numdrivers = Q_COUNTOF(net_drivers);
net_landriver_t net_landrivers[1];
const int net_numlandrivers = 0;

// ---- snd_sys.c's and the codecs' role: the sound card, 11025 Hz, 16-bit stereo, a buffer
// of 2^14 samples; no music codec ----

#define QS_SAMPLES (1 << 14)
#define QS_SPEED 11025
static short qs_dma[QS_SAMPLES];
static FILE *qs_audio;
static long qs_played; // stereo frames played since the start

static qboolean card_init(dma_t *dma) {
    memset(dma, 0, sizeof(*dma));
    shm = dma;
    dma->samplebits = 16;
    dma->speed = QS_SPEED;
    dma->channels = 2;
    dma->samples = QS_SAMPLES;
    dma->samplepos = 0;
    dma->submission_chunk = 1;
    dma->buffer = (unsigned char *)qs_dma;
    return true;
}

// The position the card has played to: the clock's stereo frames, in mono samples.
static int card_position(void) {
    long frames = (long)(qs_time * QS_SPEED);
    return (int)((frames * 2) % QS_SAMPLES);
}

static void card_nothing(void) {}

static snd_driver_t qs_card = {card_init,    card_nothing,  card_position, card_nothing,
                               card_nothing, card_nothing,  card_nothing,  "view-oracle",
                               SNDDRV_ID_SDL, true,         NULL};

void S_DriversInit(void) {}
void S_GetDriverList(snd_driver_t **p) { *p = &qs_card; }
void S_GetNullDriver(snd_driver_t **p) { *p = &qs_card; }
void S_CodecInit(void) {}
void S_CodecShutdown(void) {}

// Copies out what the card played since the last call, up to the clock.
static void play_audio(void) {
    long until = (long)(qs_time * QS_SPEED);
    for (; qs_played < until; qs_played++) {
        long at = (qs_played * 2) % QS_SAMPLES;
        fwrite(&qs_dma[at], sizeof(short), 2, qs_audio);
    }
}

// ---- the script ----

// The player at the origin `v` gives, looking at its pitch and yaw, at rest: uHexen2 has no
// setpos, so this sets the server's edict, which the next frame sends to the client.
static void place(const float v[5]) {
    edict_t *player = svs.clients[0].edict;
    player->v.origin[0] = v[0];
    player->v.origin[1] = v[1];
    player->v.origin[2] = v[2];
    player->v.angles[0] = v[3];
    player->v.angles[1] = v[4];
    player->v.angles[2] = 0;
    VectorCopy(player->v.angles, player->v.v_angle);
    player->v.velocity[0] = player->v.velocity[1] = player->v.velocity[2] = 0;
    player->v.fixangle = 1;
    SV_LinkEdict(player, false);
}

static void run_frames(long count) {
    for (long i = 0; i < count; i++) {
        qs_time += QS_FRAME;
        Host_Frame(QS_FRAME);
        play_audio();
    }
}

int main(int argc, char **argv) {
    if (argc < 3) {
        fputs("usage: hexen2-view-oracle <script> <audio> [<engine word>...]\n", stderr);
        return QS_EXIT_REFUSED;
    }
    FILE *script = fopen(argv[1], "r");
    if (!script) {
        fprintf(stderr, "hexen2-view-oracle: %s: cannot open\n", argv[1]);
        return QS_EXIT_REFUSED;
    }
    qs_audio = fopen(argv[2], "wb");
    if (!qs_audio) {
        fprintf(stderr, "hexen2-view-oracle: %s: cannot write\n", argv[2]);
        return QS_EXIT_IO;
    }
    qs_console = getenv("QS_VIEW_CONSOLE") != NULL;
    static char *words[MAX_NUM_ARGVS];
    int count = 0;
    words[count++] = "hexen2-view-oracle";
    for (int i = 3; i < argc && count < MAX_NUM_ARGVS; i++)
        words[count++] = argv[i];
    static quakeparms_t parms;
    parms.basedir = ".";
    parms.userdir = ".";
    parms.argc = count;
    parms.argv = words;
    parms.memsize = QS_MEMORY;
    parms.membase = qs_memory;
    host_parms = &parms;
    COM_ValidateByteorder();
    Host_Init();
    // VIEWDIFF-2.5: no demos at start, so hexen.rc's `startdemos` plays none.
    cls.demonum = -1;
    // VIEWDIFF-2.4: nothing is drawn but from a place to its shot.
    block_drawing = true;
    char line[1024];
    qboolean mapped = false;
    while (fgets(line, sizeof(line), script)) {
        line[strcspn(line, "\r\n")] = 0;
        char *text = line;
        while (*text == ' ' || *text == '\t')
            text++;
        if (!*text || *text == '#')
            continue;
        char *end;
        if (mapped && strncmp(text, "key ", 4))
            press_keys();
        if (!mapped) {
            if (strncmp(text, "map ", 4) || !text[4] || strchr(text + 4, ' ')) {
                fprintf(stderr, "hexen2-view-oracle: a view script starts with `map <name>`\n");
                return QS_EXIT_REFUSED;
            }
            // VIEWDIFF-1.1: on a line of its own.
            Cbuf_AddText("\n");
            Cbuf_AddText(text);
            Cbuf_AddText("\n");
            mapped = true;
        } else if (!strncmp(text, "frames ", 7)) {
            long frames = strtol(text + 7, &end, 10);
            if (end == text + 7 || *end || frames < 0) {
                fprintf(stderr, "hexen2-view-oracle: refused: %s\n", text);
                return QS_EXIT_REFUSED;
            }
            run_frames(frames);
        } else if (!strncmp(text, "place ", 6)) {
            float v[5];
            int used = 0;
            if (sscanf(text + 6, "%f %f %f %f %f%n", &v[0], &v[1], &v[2], &v[3], &v[4], &used) != 5 ||
                text[6 + used] || !sv.active) {
                fprintf(stderr, "hexen2-view-oracle: refused: %s\n", text);
                return QS_EXIT_REFUSED;
            }
            place(v);
            // VIEWDIFF-7.2: the view alone, set at each place, after any config the game ran:
            // at 120 Sbar_Draw still draws DrawFullScreenInfo, at 130, Hexen II's largest,
            // nothing on the screen.
            Cvar_Set("viewsize", "130");
            Cvar_Set("crosshair", "0");
            Cvar_Set("r_drawviewmodel", "0");
            Cvar_Set("con_notifytime", "0");
            // VIEWDIFF-2.4: drawing again, the console up.
            scr_con_current = 0;
            block_drawing = false;
        } else if (!strncmp(text, "key ", 4)) {
            int key = key_number(text + 4);
            if (key < 0 || qs_key_count >= QS_KEYS) {
                fprintf(stderr, "hexen2-view-oracle: refused: %s\n", text);
                return QS_EXIT_REFUSED;
            }
            qs_keys[qs_key_count++] = key;
            // VIEWDIFF-1.5: the menus the keys open are drawn, as after a place.
            block_drawing = false;
        } else if (!strcmp(text, "hud")) {
            // VIEWDIFF-1.5: the whole status bar and the weapon.
            Cvar_Set("viewsize", "100");
            Cvar_Set("r_drawviewmodel", "1");
            block_drawing = false;
        } else if (!strcmp(text, "toggleconsole") || !strcmp(text, "togglemenu")) {
            // VIEWDIFF-1.4: the engine's own commands, run at once.
            Cbuf_AddText(text);
            Cbuf_AddText("\n");
            Cbuf_Execute();
        } else if (!strncmp(text, "shot ", 5) && text[5]) {
            if (!write_shot(text + 5))
                return QS_EXIT_IO;
            block_drawing = true;
        } else {
            fprintf(stderr, "hexen2-view-oracle: refused: %s\n", text);
            return QS_EXIT_REFUSED;
        }
    }
    fclose(script);
    press_keys();
    return fclose(qs_audio) == 0 ? QS_EXIT_DONE : QS_EXIT_IO;
}
