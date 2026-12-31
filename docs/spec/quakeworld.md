# QuakeWorld

Prefix: `QW` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what id's QuakeWorld server and client do that WinQuake does not, as implemented by
`QW/server/` and `QW/client/` in [id-Software/Quake](https://github.com/id-Software/Quake) at
commit `bf4ac424ce754894ac8f1dae6a3981954bc9852d`, the same commit as WinQuake's specs. QuakeWorld is a
second game beside Quake's, never a change to Quake's: where this spec is silent, QuakeWorld does
what WinQuake does. Implemented by `crates/qc-progs` (`Game`) and `crates/qc-edict`
(`SystemDefs`) for L-93 ([#1175](https://github.com/quakecstudio/editor/issues/1175)); the
sections that follow the program file and its system definitions are added as the port reaches
them.

## QW-1 The program file and its system definitions

**Source:** `QW/server/pr_edict.c`, `PR_LoadProgs`; `QW/server/progdefs.h`, `globalvars_t`,
`entvars_t`, `PROGHEADER_CRC` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

QuakeWorld's game code is QuakeC compiled to the same version 6 format (PROGS-3), against its
own system definitions. Their CRC in the header tells the two games' programs apart: a program
compiled for one has its globals and fields at slots the other's engine does not expect.

### Behaviour

- **QW-1.1** The server loads `qwprogs.dat`, and `progs.dat` when there is none, where Quake's
  loads only `progs.dat`: `progs = (dprograms_t *)COM_LoadHunkFile ("qwprogs.dat"); if
  (!progs) progs = (dprograms_t *)COM_LoadHunkFile ("progs.dat");`. Either file must pass
  QW-1.2.
- **QW-1.2** The header CRC must be 54730, `#define PROGHEADER_CRC 54730`; any other fails with
  `if (progs->crc != PROGHEADER_CRC) SV_Error ("You must have the progs.dat from QuakeWorld
  installed");`. So Quake's 5927 (PROGS-3.2) is refused by QuakeWorld's engine, and 54730 by
  Quake's.
- **QW-1.3** The system globals are the 62 of `globalvars_t`, slots 28 to 89: Quake's 64
  (EDICT-2.1) less `deathmatch`, `coop` and `teamplay`, with `entity newmis` after
  `frametime`, `int newmis;` in the struct. The table below gives each slot that differs from
  Quake's.
- **QW-1.4** The system fields are the 102 of `entvars_t`, slots 0 to 101: Quake's 105
  (EDICT-3.1) less `punchangle` and `idealpitch`, with `float lastruntime` after `ltime`. A
  mod's own fields follow from slot 102.
- **QW-1.5** The engine reaches each system global and field as a member of the struct its own
  `progdefs.h` declares, so the code QuakeWorld shares with WinQuake reads and writes QuakeWorld's
  slots of the same names: `OP_STATE` is the same C, `ed->v.nextthink = pr_global_struct->time +
  0.1;`, against QuakeWorld's `entvars_t`. A system global or field is found by name in the
  game's own definitions, and one the game does not declare (QW-1.3, QW-1.4) is not there to read
  or write.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `QW_PROGS_HEADER_CRC` | 54730 | `QW/server/progdefs.h`, `PROGHEADER_CRC` |

| Global | Quake's slot | QuakeWorld's slot |
| --- | --- | --- |
| `newmis` | none | 33 |
| `force_retouch` to `mapname` | 33 to 34 | 34 to 35 |
| `deathmatch`, `coop`, `teamplay` | 35 to 37 | none |
| `serverflags` to `SetChangeParms` | 38 to 91 | 36 to 89 |

| Field | Quake's slot | QuakeWorld's slot |
| --- | --- | --- |
| `lastruntime` | none | 8 |
| `movetype` to `avelocity` | 8 to 22 | 9 to 23 |
| `punchangle` | 25 | none |
| `classname` to `v_angle` | 28 to 70 | 26 to 68 |
| `idealpitch` | 73 | none |
| `netname` to `noise3` | 74 to 104 | 71 to 101 |

### Test vectors

`qw-qc/qwprogs.dat` at the same commit, read on 2026-12-02, has header version 6, CRC 54730 and 194
entity fields. Its global definitions put `self` at 28, `newmis` at 33 and `SetChangeParms` at 89.
Its field definitions put `lastruntime` at 8 and `noise3` at 101. Every system name is at the slot
the tables above give.

## QW-2 The edict array

**Source:** `QW/server/pr_edict.c`, `ED_Alloc`; `QW/server/sv_init.c`, `SV_SpawnServer`;
`QW/client/bothdefs.h`, `MAX_EDICTS`; `QW/client/protocol.h`, `MAX_CLIENTS`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-2.1** The array holds 768 edicts, `#define MAX_EDICTS 768`, and keeps all 32 client
  slots after the world whatever `maxclients` is: `#define MAX_CLIENTS 32`, `sv.num_edicts =
  MAX_CLIENTS+1;`, where Quake keeps `maxclients` of them (EDICT-1.8). `ED_Alloc` scans from
  there, `for ( i=MAX_CLIENTS+1 ; i<sv.num_edicts ; i++)`, with Quake's test of a free edict
  (EDICT-6.1, EDICT-6.3). `maxclients` above 32 is clamped by the server, `if (
  maxclients.value > MAX_CLIENTS ) Cvar_SetValue ("maxclients", MAX_CLIENTS);`; the edict store
  refuses it. A client's edict is 1 to 32 whatever `maxclients` is, as the builtins test it, `if
  (entnum < 1 || entnum > MAX_CLIENTS)`, where Quake's test `svs.maxclients`. A store made with a
  smaller array takes 768, as EDICT-1.10 takes 600 for Quake.
- **QW-2.2** With every edict in use and none free, `ED_Alloc` takes the last one instead of
  failing (EDICT-6.2): `Con_Printf ("WARNING: ED_Alloc: no free edicts\n"); i--; // step on
  whatever is the last edict`, then `SV_UnlinkEdict(e);` and `ED_ClearEdict (e);`, without
  `sv.num_edicts++`. The edict's fields are zeroed and its free flag cleared, as for any edict it
  takes (EDICT-6.5). The last edict is the array's, whose size EDICT-1.10 names. Every edict
  `ED_Alloc` takes is unlinked afterwards, since a free one was unlinked by `ED_Free`. The
  warning is console output, which the simulation does not model (EDICT-8.2's messages likewise,
  DIFF-3.5).
- **QW-2.3** EDICT-3.5's bound, the most field slots before 768 edicts of EDICT-1.1's size pass
  2147483647 bytes, is 699026, `(2147483647 / 768 - 96) / 4` with each division rounded down. A
  QuakeWorld progs with more is refused when the edict store is set up.
- **QW-2.4** Not id's: a progs loaded again over the running map (WORLD-10.1) must be for the same
  game as the one it replaces, since the two games keep different client slots and arrays. One for
  the other game is refused, and the map is loaded again instead.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `QW_LIMIT_MAX_EDICTS` | 768 | `QW/client/bothdefs.h`, `MAX_EDICTS` |
| `QW_LIMIT_MAX_CLIENTS` | 32 | `QW/client/protocol.h`, `MAX_CLIENTS` |
| `QW_EDICT_MAX_FIELDS` | 699026 | QW-2.3 |

## QW-3 The builtin table

**Source:** `QW/server/pr_cmds.c`, `pr_builtin`, `pr_numbuiltins`, `PF_Fixme`, `PF_logfrag`,
`PF_stof`, `PF_setmodel`, `PF_setsize`, `PF_sound`, `PF_bprint`, `PF_sprint`, `PF_centerprint`,
`PF_stuffcmd`, `PF_changelevel`, `PF_aim`, `PF_newcheckclient`, `WriteDest`, `Write_GetClient`,
`PF_WriteByte` to `PF_WriteEntity`, `PF_multicast`; `QW/server/sv_send.c`, `SV_StartSound`,
`SV_Multicast`; `QW/server/sv_init.c`, `SV_FlushSignon`, `SV_SpawnServer`; `QW/client/common.c`,
`SZ_GetSpace` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-3.1** The table has 83 entries, Quake's 79 (LIMIT-5.1) and four more, `int
  pr_numbuiltins = sizeof(pr_builtin)/sizeof(pr_builtin[0]);`, so a builtin number must be below
  83 (VM-14.7).
- **QW-3.2** Entries 0 to 78 are Quake's but for #48, `particle` in Quake's and `PF_Fixme` in
  QuakeWorld's, so calling it fails with `PR_RunError ("unimplemented bulitin");` (BUILTIN-1.2).
  #79 is `PF_logfrag`, #80 `PF_infokey`, #81 `PF_stof` and #82 `PF_multicast`.
- **QW-3.3** `stof(s)` is `G_FLOAT(OFS_RETURN) = atof(s);`, as vkQuake's (BUILTIN-18.25).
  `logfrag(killer, killed)` reads both with `NUM_FOR_EDICT`, returns when either is not a client,
  `if (e1 < 1 || e1 > MAX_CLIENTS || e2 < 1 || e2 > MAX_CLIENTS) return;`, and otherwise writes
  the two clients' names to the frag log, `s = va("\\%s\\%s\\\n",svs.clients[e1-1].name,
  svs.clients[e2-1].name);`, which the server keeps (QW-20.1). `infokey` and `multicast` read
  and write the server's info strings and network buffers, and are specified with the server.
- **QW-3.4** Not id's: the mock engine's profiles (BUILTIN-18) extend Quake's table only. A
  QuakeWorld progs runs QuakeWorld's table, its 83 entries and its `PF_Fixme` at #48, under any
  profile, and its gaps fail as the profile's `PF_Fixme` does (BUILTIN-1.2, BUILTIN-18.2), or
  return 0 in the compiler differential (DIFF-12.26). FTEQW has a table of its own (FTEBI-1).
- **QW-3.5** **Withdrawn** 2026-12-02: the simulation runs QuakeWorld's server, so a
  QuakeWorld progs makes a world; replaced by QW-7.1.
- **QW-3.6** `setmodel(e, m)` fails for a model not precached and sets `model` and
  `modelindex` as Quake's does (BUILTIN-9.3, BUILTIN-9.4), but sizes and links only an inline
  model: `if (m[0] == '*') { mod = Mod_ForName (m, true); VectorCopy (mod->mins, e->v.mins);
  VectorCopy (mod->maxs, e->v.maxs); VectorSubtract (mod->maxs, mod->mins, e->v.size);
  SV_LinkEdict (e, false); }`. Any other model leaves `mins`, `maxs`, `size` and the edict's
  link as they were.
- **QW-3.7** `setsize(e, min, max)` sets `mins`, `maxs` and `size` and links, `VectorCopy (min,
  e->v.mins); VectorCopy (max, e->v.maxs); VectorSubtract (max, min, e->v.size); SV_LinkEdict
  (e, false);`, with no test of backwards bounds: where Quake's fails (BUILTIN-9.2), a negative
  `size` is kept.
- **QW-3.8** `sound(e, chan, samp, vol, atten)` reads the sample, then fails with `SV_Error` for
  a volume outside 0 to 255 or an attenuation outside 0 to 4, as Quake's (BUILTIN-12.1), and for
  a channel outside 0 to 15, `if (channel < 0 || channel > 15)`, where Quake's allows 0 to 7. A
  sample not precached does nothing, `Con_Printf ("SV_StartSound: %s not precacheed\n",
  sample); return;`, before `e` is read through `NUM_FOR_EDICT`. The message goes to the
  multicast buffer, emptied by every multicast, so it is never dropped for a full datagram as
  Quake's is (BUILTIN-12.2).
- **QW-3.9** The print builtins read their parameters and send to clients' reliable messages
  (QW-13.3). `bprint(level, s...)` reads the level, `level =
  G_FLOAT(OFS_PARM0);`, and the text from the second parameter, `s = PF_VarString(1);`.
  `sprint(e, level, s...)` reads the edict, the level and the text from the third, then for an
  edict outside the clients prints and returns, `if (entnum < 1 || entnum > MAX_CLIENTS) {
  Con_Printf ("tried to sprint to a non-client\n"); return; }`; `centerprint(e, s...)` reads the
  edict and the text from the second and does the same. `stuffcmd(e, s)` fails for an edict
  outside the clients, `PR_RunError ("Parm 0 not a client");`, and the text `disconnect` with its
  newline drops the client as the frame's messages are sent, `if (strcmp(str, "disconnect\n")
  == 0) { cl->drop = true; return; }`, running `ClientDisconnect` (QW-9.7). A slot not in use keeps
  the mark until a client connects to it, which clears it, `memset (newcl, 0,
  sizeof(client_t));`. `changelevel(s)` runs
  once a level, `if (svs.spawncount == last_spawncount) return;`, and adds `map <s>` to the
  command buffer, `Cbuf_AddText (va("map %s\n",s));`. `aim(e, speed)` returns `v_forward` for a
  client whose userinfo asks for no aim, `if (i>0 && i<MAX_CLIENTS) { noaim = Info_ValueForKey
  (svs.clients[i-1].userinfo, "noaim"); if (atoi(noaim) > 0)`, which leaves out slot 32, and
  `checkclient`'s cycle runs over all `MAX_CLIENTS` slots, `if (check > MAX_CLIENTS) check =
  MAX_CLIENTS;`, whatever `maxclients` is.
- **QW-3.10** QuakeWorld's message buffers are its own. `WriteByte` to `WriteEntity` test the
  destination as a float first, `if (G_FLOAT(OFS_PARM0) == MSG_ONE)`, and send exactly 1.0 to
  `msg_entity`'s client, which must be one, `if (entnum < 1 || entnum > MAX_CLIENTS) PR_RunError
  ("WriteDest: not a client");`, on its reliable message (QW-13.3). Any other destination is
  truncated by `WriteDest`, `dest = G_FLOAT(OFS_PARM0);`: 0 is `sv.datagram`, a value that
  truncates to 1 is `SV_Error("Shouldn't be at MSG_ONE");`, 2 `sv.reliable_datagram`, 3
  `sv.signon`, only while the map loads, `if (sv.state != ss_loading) PR_RunError ("PF_Write_*:
  MSG_INIT can only be written in spawn functions");`, 4 `sv.multicast`, and any other
  `PR_RunError ("WriteDest: bad destination");`. Each buffer holds 1450 bytes, `MAX_DATAGRAM` and
  `MAX_MSGLEN`; a write past the end fails, `Sys_Error ("SZ_GetSpace: overflow without
  allowoverflow set (%d)", buf->maxsize);`, but for `sv.datagram`, `sv.datagram.allowoverflow =
  true;`, which empties instead, and fails only for a write longer than the whole buffer,
  `Sys_Error ("SZ_GetSpace: %i is > full buffer size", length);`. After each spawn function of
  the map, and before each baseline's 16 bytes (QW-7.3), `MSG_WriteByte
  (&sv.signon,svc_spawnbaseline);` and on, `SV_FlushSignon` moves to the next signon buffer
  once 512 bytes or fewer are left, `if (sv.signon.cursize < sv.signon.maxsize - 512) return;`,
  and fails on the eighth, `SV_Error ("sv.num_signon_buffers == MAX_SIGNON_BUFFERS-1");`. `multicast(org, to)` truncates `to`, fails
  for a kind outside `MULTICAST_ALL` to `MULTICAST_PVS_R`, 0 to 5, `SV_Error ("SV_Multicast: bad
  to:%i", to);`, and otherwise empties the multicast buffer, `SZ_Clear (&sv.multicast);`; what it
  sends to each client is not kept.

## QW-4 Strings

**Source:** `QW/server/pr_exec.c`, `PR_GetString`, `PR_SetString`; `QW/server/progs.h`,
`MAX_PRSTR`; `QW/server/pr_edict.c`, `PR_LoadProgs`, `ED_ParseEpair`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-4.1** A string value is an offset into the progs' strings or, negated, an index into a
  table of engine strings: `if (num < 0) return pr_strtbl[-num]; return pr_strings + num;`.
  `PR_SetString` gives a string the engine made below the progs in memory the next index, and
  any other its offset. Only the text is observable to QuakeC, through the string opcodes and
  builtins, so the engine strings are compared by text, as Quake's are (EDICT-13.3).
- **QW-4.2** The table holds `#define MAX_PRSTR 1024` entries and is emptied when a progs loads,
  `num_prstr = 0;`. Its search, `for (i = 0; i <= num_prstr; i++) if (pr_strtbl[i] == s)
  break; if (i < num_prstr) return -i;`, misses the newest entry, which is added a second time,
  so a pointer takes at most two entries. id's code sets only fixed buffers this way: `ftos` and
  `vtos`'s `pr_string_temp`, `mapname`'s `sv.name`, the world's model name, each client's
  `netname`, and `infokey`'s results. That is at most 41 pointers and 82 entries, so the table's
  `Sys_Error("MAX_PRSTR")` is never reached, and no limit is modelled.
- **QW-4.3** `num_prstr` counts the entries given since the progs loaded, each `PR_SetString`
  of a fixed buffer QW-4.2 names adding one unless it finds the buffer's entry, and the server
  console's `status` prints it, `"packets/frame    : %5.2f (%d)\n"` (QW-23.6). The count is
  modelled for that line alone: a string's text is what QuakeC sees (QW-4.1).

## QW-5 The server frame

**Source:** `QW/server/sv_main.c`, `SV_Frame`; `QW/server/sv_phys.c`, `SV_Physics`,
`SV_ProgStartFrame`, `SV_RunEntity`, `SV_RunNewmis`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-5.1** A server frame draws one random number, `rand ();`, then unless the server is
  paused moves both clocks on by the frame's time as a float, `void SV_Frame (float time)` and
  `realtime += time; sv.time += time;`, and runs the physics (QW-5.2). Then it reads each
  client's packet, `SV_ReadPackets ();`, in slot order, and runs the console's buffer. The
  clients are not moved by the physics: their string commands run as their packets are read
  (QW-8). Last, `SV_SendClientMessages ();` empties the datagrams, `SZ_Clear
  (&sv.reliable_datagram); SZ_Clear (&sv.datagram);`, so what a frame writes to them never
  counts against the next.
- **QW-5.2** The physics wait on the server's own clock: `host_frametime = realtime - old_time;
  if (host_frametime < sv_mintic.value) return;`, with `static double old_time` starting at 0.
  A longer wait is cut to `sv_maxtic`, `if (host_frametime > sv_maxtic.value) host_frametime =
  sv_maxtic.value;`, and the clock that ran is kept, `old_time = realtime;`, so the time cut off
  is lost. At 72 frames a second and `sv_mintic` 0.03 the physics run every third frame, with
  `frametime` the three frames' time stored as a float.
- **QW-5.3** A run sets `frametime`, runs `StartFrame` with `self` and `other` the world and
  `time` the server's, then takes every edict in order, the world first. A free one is skipped.
  While `force_retouch` is set each is linked again with its touches, `SV_LinkEdict (ent, true);`,
  the clients included; then the clients, `if (i > 0 && i <= MAX_CLIENTS) continue;`, are skipped
  and each other edict runs (QW-5.4) and then `newmis` (QW-5.5). Edicts spawned during the run
  are reached, as the loop reads `sv.num_edicts` each time. At the end `force_retouch` counts
  down by one if set.
- **QW-5.4** An edict runs once for each value of the clock: `if (ent->v.lastruntime ==
  (float)realtime) return; ent->v.lastruntime = (float)realtime;`. Then it moves by its movetype,
  Quake's movers with QW-6's differences. There is no case for `MOVETYPE_WALK`, which falls to
  `SV_Error ("SV_Physics: bad movetype %i", (int)ent->v.movetype);`, as any other value does.
- **QW-5.5** An entity `newmis` names runs at once, after the edict whose run made it: `if
  (!pr_global_struct->newmis) return; ... host_frametime = 0.05; pr_global_struct->newmis = 0;
  SV_RunEntity (ent);`. `host_frametime` is not set back, so every edict after it in the same run
  moves by 0.05 of a second; the `frametime` global keeps the run's value.

## QW-6 Physics

**Source:** `QW/server/sv_phys.c`, `SV_RunThink`, `SV_FlyMove`, `SV_AddGravity`, `SV_Push`,
`SV_PushMove`, `SV_Physics_Pusher`, `SV_Physics_Toss`, `SV_Physics_Step`; `QW/server/world.c`,
`SV_PointContents`; `QW/client/mathlib.c`, `Length`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`). Each statement is a difference
from Quake's movers (PHYS); what it does not name is Quake's. The fly-move's loop also begins
with its trace, without Quake's `if (!ent->v.velocity[0] && !ent->v.velocity[1] &&
!ent->v.velocity[2]) break;`, which no program can see: a trace that does not move ends where it
starts, and one in a solid zeroes a velocity that is already zero.

### Behaviour

- **QW-6.1** A think runs again while the next one still falls in the frame: `do { thinktime =
  ent->v.nextthink; if (thinktime <= 0) return true; if (thinktime > sv.time + host_frametime)
  return true; ... PR_ExecuteProgram (ent->v.think); if (ent->free) return false; } while (1);`,
  where Quake's runs one. A think that frees its entity stops the entity's move.
- **QW-6.2** Gravity is the level's, read once (QW-7.3), with no per-entity scale:
  `ent->v.velocity[2] -= scale * movevars.gravity * host_frametime;` with `scale` 1, and
  QuakeWorld's system fields have no `gravity` (QW-1.4). A step mover's landing sound tests
  `if (ent->v.velocity[2] < movevars.gravity*-0.1)`, compared in double, as Quake's `sv_gravity`
  test is.
- **QW-6.3** A tossed entity moving up leaves the ground before it moves: `if
  (ent->v.velocity[2] > 0) ent->v.flags = (int)ent->v.flags & ~FL_ONGROUND;`, before Quake's
  `if ( ((int)ent->v.flags & FL_ONGROUND) ) return;`.
- **QW-6.4** A pusher moves the others by adding to their origins, never by a trace. It moves
  first and is linked; then each edict from 1 that is not free and not `MOVETYPE_PUSH`, `NONE` or
  `NOCLIP` is tested. One already stuck with the pusher `SOLID_NOT` is left; the pusher is then
  `SOLID_BSP`, whatever it was. One not standing on the pusher, `FL_ONGROUND` with its
  `groundentity` the pusher, is passed over when its box is clear of the pusher's moved box or
  it is not stuck. The rest move by the push and are linked if no longer stuck; one stuck both
  moved and where it was is left moved, or put back if not stuck there. One still stuck is
  linked where it is if flat, `if (check->v.mins[0] == check->v.maxs[0])`, and flattened to a
  corpse, `check->v.mins[0] = check->v.mins[1] = 0; VectorCopy (check->v.mins, check->v.maxs);`,
  if `SOLID_NOT` or `SOLID_TRIGGER`. Any other blocks: the pusher goes back, its `blocked` runs
  with `self` the pusher and `other` the blocker, each entity moved goes back and is linked, and
  the push fails.
- **QW-6.5** A pusher's `ltime` moves on only when its push did not fail, `if (SV_Push (pusher,
  move)) pusher->v.ltime += movetime;`, or at once with a zero velocity.
- **QW-6.6** A pusher's think that moves the pusher pushes the others along that move. The origin
  before the think is kept. If the think did not free the pusher and moved it by more than `if (l >
  1.0/64)`, it goes back to that origin and `SV_Push` moves it by the difference. `Length` sums the
  squares in float and takes the root in double, stored as a float. The think's `time` is the
  server's, `pr_global_struct->time = sv.time;`.
- **QW-6.7** A point's contents are the world hull's, `return SV_HullPointContents
  (&sv.worldmodel->hulls[0], 0, p);`, the current contents kept, where Quake's
  `SV_PointContents` makes each current water (WORLD-2.2). `pointcontents` and the movers read it.
- **QW-6.8** Not id's: a move whose thinks run 100000 times, `LIMIT_RUNAWAY` (LIMIT-4.1), with the
  next still due in the frame fails with the fatal error `SV_RunThink: more than 100000 thinks in
  one move`. id's loop (QW-6.1) has no bound, so a think that sets `nextthink` to `time` hangs
  qwsv; a run of qwsv that ends never reaches the bound, so the bound changes no result the
  oracle can give.
## QW-7 The level

**Source:** `QW/server/sv_init.c`, `SV_SpawnServer`, `SV_CreateBaseline`, `SV_ModelIndex`;
`QW/server/pr_edict.c`, `ED_LoadFromFile`; `QW/server/sv_phys.c`, `SV_SetMoveVars`;
`QW/server/sv_main.c`, `SV_InitLocal`; `QW/server/model.c`, `Mod_LoadBrushModel`;
`QW/client/md4.c`, `Com_BlockChecksum` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-7.1** A QuakeWorld progs makes a world: the map spawns as `SV_SpawnServer` does it.
  `svs.spawncount++;`, so the first level's is 1 and each later level's one more, and `sv.time =
  1.0;`, while `realtime` and `SV_Physics`'s `old_time` go on from the last level. The world's edict gets
  the map's model, `ent->v.modelindex = 1;`, `SOLID_BSP` and `MOVETYPE_PUSH`; then `mapname`
  and `serverflags` are set, and `SV_ProgStartFrame ();` runs `StartFrame` before
  `ED_LoadFromFile` spawns a single entity. There are no `deathmatch`, `coop` or `skill`
  globals to set (QW-1.3).
- **QW-7.2** Spawning the map's entities drops each with `SPAWNFLAG_NOT_DEATHMATCH`, `if
  (((int)ent->v.spawnflags & SPAWNFLAG_NOT_DEATHMATCH))`, whatever the settings, and none by
  skill. A key is read as written: there is no trimming of trailing spaces as in Quake's
  (EDICT-8.2).
- **QW-7.3** After the entities spawn, `SV_Physics ();` runs twice, which on the first level,
  with the clock at 0, runs nothing (QW-5.2). Then `SV_SetMoveVars();` copies the movement
  settings into `movevars`, among them `movevars.gravity = sv_gravity.value;`, which the
  physics read until the next level (QW-6.2), and the baselines are made. Every client slot
  gets one, `if (entnum > MAX_CLIENTS && !svent->v.modelindex) continue;`, with
  `SV_ModelIndex("progs/player.mdl")`, which fails with `SV_Error ("SV_ModelIndex: model %s not
  precached", name);` unless the level precached it.
- **QW-7.4** **Withdrawn** 2026-12-04: it said `qport` and the system information
  `serverinfo` keeps were not modelled, and both are (QW-9.4, QW-21); replaced by QW-7.6.
- **QW-7.5** Loading the map takes two checksums of it, `mod->checksum` over every lump but the
  entities', `if (i == LUMP_ENTITIES) continue;`, and `mod->checksum2` over those but the
  visibility, the leaves and the nodes too, `if (i == LUMP_VISIBILITY || i == LUMP_LEAFS || i ==
  LUMP_NODES) continue;`, each the lumps' `Com_BlockChecksum`s exclusive-ored, `mod->checksum
  ^= LittleLong(Com_BlockChecksum(mod_base + header->lumps[i].fileofs,
  header->lumps[i].filelen));`. `Com_BlockChecksum` is the MD4 digest of the block (id's file
  is derived from the RSA Data Security, Inc. MD4 Message-Digest Algorithm), its four words
  exclusive-ored, `val = digest[0] ^ digest[1] ^ digest[2] ^ digest[3];`, its `UINT4` 32 bits
  as on the original x86 build, `typedef unsigned long int UINT4;`. A new build of the running
  map swapped in (BRIDGE-4.15) takes the new build's checksums.
- **QW-7.6** The server's settings are QuakeWorld's, with its defaults: among them
  `deathmatch` 1, `sv_aim` 2, `sv_mintic` 0.03, `sv_maxtic` 0.1, `sv_gravity` 800 and
  `sv_maxspeed` 320. Quake's `skill`, `coop` and `noexit` are not QuakeWorld's settings, and
  `cvar` of a name the server does not have returns 0 (BUILTIN-11.7). The system information
  `serverinfo` keeps is QW-9.4's, and a client's `qport` QW-21's.

## QW-8 Clients signing on

**Source:** `QW/server/sv_main.c`, `SVC_DirectConnect`; `QW/server/sv_user.c`, `SV_Spawn_f`,
`SV_Begin_f`, `ucmds`, `SV_ExecuteUserCommand`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-8.1** `connect` takes a free slot for the client under the name it gives and runs
  `SetNewParms` with `self` left as it was, `PR_ExecuteProgram (pr_global_struct->SetNewParms);`,
  then keeps `parm1` to `parm16` as the client's, `newcl->spawn_parms[i] =
  (&pr_global_struct->parm1)[i];`.
- **QW-8.2** `spawn <count> <n>` does nothing for a client not in the connected state, `if
  (host_client->state != cs_connected)`, and starts the client over for another level's count,
  `if ( atoi(Cmd_Argv(1)) != svs.spawncount )`, or a start past the clients, `if ( n < 0 || n >
  MAX_CLIENTS )`; neither runs QuakeC. Otherwise the client's edict is cleared, `memset (&ent->v,
  0, progs->entityfields * 4);`, its `colormap` its number, `team` 0 and `netname` the client's
  name, and the progs' own fields `gravity` and `maxspeed`, when it has them, set to 1 and
  `sv_maxspeed`.
- **QW-8.3** `begin <count>` does nothing for a spawned client; otherwise the client is spawned,
  `host_client->state = cs_spawned;`, before its count is checked. For another level's count it
  is started over and runs no QuakeC. Otherwise its parms are copied to `parm1` to `parm16`, and
  `ClientConnect` and then `PutClientInServer` run, each with `time` the server's and `self` the
  client's edict.
- **QW-8.4** The other signon commands send the client what it asks for (QW-13.8) and run no
  QuakeC. There is no `god` in `ucmds`; a command not in the table prints `"Bad user command:
  %s\n"` (QW-13.2). `setinfo` is QW-9.5, and the rest of `ucmds` are QW-13.10 to QW-13.13.
- **QW-8.5** Not id's: a QuakeWorld route's clients send their commands in the server frames
  qwsv read them, from the oracle's schedule of `<frame> <client> <command>` lines, so qs-sim's
  frames meet the same commands. Its clients are named `player`, `player2` and so on, as the
  oracle's.
- **QW-8.6** Before connecting, a client asks for a challenge. `SVC_GetChallenge` keeps one per
  address and makes it only for an address it has none for, `svs.challenges[oldest].challenge =
  (rand() << 16) ^ rand();`, so it draws two random numbers the first time and none after. The
  simulation's clients share one address, so only the server's first `getchallenge` draws.

## QW-9 Info strings and clients

**Source:** `QW/client/common.c`, `Info_ValueForKey`, `Info_RemoveKey`,
`Info_SetValueForStarKey`, `Info_SetValueForKey`; `QW/client/common.h`, `MAX_INFO_STRING`,
`MAX_SERVERINFO_STRING`, `MAX_LOCALINFO_STRING`; `QW/client/cvar.c`, `Cvar_Set`,
`Cvar_RegisterVariable`; `QW/server/sv_main.c`, `SVC_DirectConnect`, `SV_ExtractFromUserinfo`,
`SV_DropClient`, `SV_CheckTimeouts`, `SV_CheckVars`, `SV_CalcPing`, `SV_InitLocal`;
`QW/server/sv_user.c`, `SV_SetInfo_f`, `SV_Begin_f`, `SV_SpawnSpectator`; `QW/server/sv_init.c`,
`SV_SpawnServer`; `QW/server/sv_ccmds.c`, `SV_SendServerInfoChange`; `QW/server/pr_edict.c`,
`PR_LoadProgs`; `QW/server/pr_cmds.c`, `PF_infokey`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-9.1** The server keeps three kinds of info string, text of `\key\value` pairs: the
  serverinfo, `char info[MAX_SERVERINFO_STRING];` with `#define MAX_SERVERINFO_STRING 512`, the
  `localinfo`, `#define MAX_LOCALINFO_STRING 32768`, and each client slot's userinfo, `char
  userinfo[MAX_INFO_STRING];` with `#define MAX_INFO_STRING 196`. Each is C text, ending at its
  first NUL.
- **QW-9.2** `Info_ValueForKey (s, key)` skips one leading separator and walks the pairs,
  returning the value of the first whose key is `key` exactly, `if (!strcmp (key, pkey) ) return
  value[valueindex];`, and `""` when the text ends inside a key or after the last pair. The value
  is copied into the next of four static buffers, `static char value[4][512];` and `valueindex =
  (valueindex + 1) % 4;`, taken by every call, found or not, so a string QuakeC holds from one
  (QW-9.6) changes when the fourth lookup after it writes the same buffer.
- **QW-9.3** `Info_RemoveKey` takes out the first pair whose key matches, its leading separator with
  it, `strcpy (start, s);`. `Info_SetValueForStarKey` refuses these:
  - a key or value with a separator or a quote, `Con_Printf ("Can't use keys or values with a
    \\\n");`;
  - one longer than 63 bytes, `if (strlen(key) > 63 || strlen(value) > 63)`;
  - a new value that would not fit in place of the old, `if (strlen(value) - strlen(v) + strlen(s) >
    maxsize)`.

  Otherwise it removes the key and stops for an empty value, `if (!value || !strlen(value))
  return;`. It then appends `\key\value` unless that passes the size, `if ((int)(strlen(new) +
  strlen(s)) > maxsize)`. The appended bytes keep only those above 13, `if (c > 13) *s++ = c;`, and,
  unless the server's `sv_highchars` is set, each is cut to 7 bits and kept only from 32 to 127, `c
  &= 127; if (c < 32 || c > 127) continue;`. `Info_SetValueForKey` refuses a key starting `*`,
  `Con_Printf ("Can't set * keys\n");`, and is otherwise the same.
- **QW-9.4** The serverinfo holds the server's settings flagged as such, `fraglimit`, `timelimit`,
  `teamplay`, `samelevel`, `maxclients`, `maxspectators`, `hostname`, `deathmatch`, `spawn` and
  `watervis`, each written as it is registered, `Cvar_Set (variable->name, value);`, and set, `if
  (var->info) { Info_SetValueForKey (svs.info, var_name, value, MAX_SERVERINFO_STRING);`, then the
  version, `Info_SetValueForStarKey (svs.info, "*version", va("%4.2f", VERSION),
  MAX_SERVERINFO_STRING);` with `#define VERSION 2.40`. Loading the progs adds its checksum,
  `sprintf (num, "%i", CRC_Block ((byte *)progs, com_filesize)); Info_SetValueForStarKey (svs.info,
  "*progs", num, MAX_SERVERINFO_STRING);`, and a level that has spawned its name,
  `Info_SetValueForKey (svs.info, "map", sv.name, MAX_SERVERINFO_STRING);`. Each of these sets looks
  its key up first, `if (*(v = Info_ValueForKey(s, key)))`, in the next buffer of QW-9.2. Each
  frame, `SV_CheckVars` does nothing unless `password` or `spectator_password` was set since it last
  looked, `if (password.string == pw && spectator_password.string == spw) return;`. Otherwise it
  sets `needpass` to 1 for a players' password, 2 for a spectators' and 3 for both, or removes it
  for neither. A password counts unless empty or `none`, `if (pw && pw[0] && strcmp(pw, "none")) v
  |= 1;`.
- **QW-9.5** `SVC_DirectConnect` reads the connecting userinfo, `strncpy (userinfo, Cmd_Argv(4),
  sizeof(userinfo)-2);`. A `spectator` key other than `0` makes a spectator, refused unless it
  matches `spectator_password` when that is set and not `none`, and the key becomes `*spectator` 1;
  otherwise the `password` key is checked the same way against `password` and removed. With
  `sv_highchars` 0 the slot keeps only the bytes from 32 to 127, `if (*q > 31 && *q <= 127) *p++ =
  *q;`, up to `sizeof(newcl->userinfo)-1`. `maxclients` and `maxspectators` are cut to
  `MAX_CLIENTS`, and a client past its kind's limit is refused, `"server is full"`.
  `SV_ExtractFromUserinfo` then takes the client's name from the userinfo's `name`:
  - It takes at most 79 bytes, `strncpy(newname, val, sizeof(newname) - 1);`, trimmed of spaces,
    carriage returns and line feeds.
  - It is `unnamed` when empty or `console`, `if (!val[0] || !stricmp(val, "console"))`.
  - It is numbered while another spawned client has it, `sprintf(newname, "(%d)%-.40s", dupc++,
    p);`.

  A client that changes its name more than five times within five seconds of the first change is
  dropped, `else if (cl->lastnamecount++ > 4)`. The client's edict's `netname` points to its name,
  `ent->v.netname = PR_SetString(host_client->name);`, so it follows every change and is empty once
  the client is dropped. Its `rate` is kept from 500 to 10000 and its `msg` print level read.
  `setinfo <key> <value>` sets a key of the userinfo but a star key, `if (Cmd_Argv(1)[0] == '*')
  return;`. A change runs `SV_ExtractFromUserinfo` again, then goes to every client, `MSG_WriteByte
  (&sv.reliable_datagram, svc_setinfo);`. It has the slot, the key and the key's value looked up
  once more, `MSG_WriteString (&sv.reliable_datagram, Info_ValueForKey(host_client->userinfo,
  Cmd_Argv(1)));`, into the buffer of QW-3.10. `begin` looks up the userinfo's `pmodel` and
  `emodel`, `pmodel = atoi(Info_ValueForKey (host_client->userinfo, "pmodel"));`, after
  `ClientConnect` and `PutClientInServer` (QW-8.3). Each lookup takes one of the buffers of QW-9.2.
- **QW-9.6** `infokey(e, key)` reads:
  - for the world, the serverinfo's value, or `localinfo`'s when that is empty, `if ((value =
    Info_ValueForKey (svs.info, key)) == NULL || !*value) value = Info_ValueForKey(localinfo,
    key);`;
  - for a client slot and `ip`, its address, `NET_BaseAdrToString
    (svs.clients[e1-1].netchan.remote_address)`, `127.0.0.1` for the simulation's local clients and
    `0.0.0.0` for a slot never used;
  - for a client slot and `ping`, its ping, `sprintf(ov, "%d", ping);`;
  - for a client slot and any other key, its userinfo's value;
  - for any other edict, `""`.

  The ping is `SV_CalcPing`'s mean of the client's frames' round trips in milliseconds, `9999` when
  none has one, `if (!count) return 9999;`, over the frames the netchan model keeps (QW-12.7).
- **QW-9.7** `SV_DropClient` does these in turn:
  - It runs `ClientDisconnect` for a spawned player, or `SpectatorDisconnect` for a spawned
    spectator when the progs has one, each with `self` the client's edict.
  - It makes the client a zombie with no frags, name or userinfo, `drop->state = cs_zombie;`,
    `drop->edict->v.frags = 0;`, `memset (drop->userinfo, 0, sizeof(drop->userinfo));`.
  - It prints `"Client %s removed\n"` or `"Spectator %s removed\n"` to the console.
  - It sends everyone the slot's details (QW-13.5).

  A client `stuffcmd`'s `disconnect` marked (QW-3.9) is dropped as the frame's messages are sent,
  `if (c->drop) { SV_DropClient(c); c->drop = false; continue; }`. Each frame `SV_CheckTimeouts`
  frees a zombie's slot once `zombietime` has passed since it was dropped, `realtime -
  cl->connection_started > zombietime.value`. It unpauses a paused server with no player connected,
  `SV_TogglePause("Pause released since no players are left.\n");`. That prints the text to every
  slot not free, `SV_BroadcastPrintf (PRINT_HIGH, "%s", msg);`, and sends each of them the pause,
  `ClientReliableWrite_Begin (cl, svc_setpause, 2);`. A local client sends a packet every frame, so
  none times out.
- **QW-9.8** A spectator's `begin` runs `SV_SpawnSpectator`. It puts its edict at the origin with
  `view_ofs` 22 up, `sv_player->v.view_ofs[2] = 22;`. Then it puts it at the first
  `info_player_start` from edict `MAX_CLIENTS - 1` on, `for (i=MAX_CLIENTS-1 ; i<sv.num_edicts ;
  i++)`. Then `SpectatorConnect` runs when the progs has one, with its parms, `time` and `self` set
  as a player's are.
- **QW-9.9** Setting a serverinfo setting, as `cvar_set`, the console or `Cvar_SetValue` does,
  also tells the clients, `SV_SendServerInfoChange(var_name, value);`, once a level has begun
  to spawn, `if (!sv.state) return;`: `MSG_WriteByte (&sv.reliable_datagram, svc_serverinfo);
  MSG_WriteString (&sv.reliable_datagram, key); MSG_WriteString (&sv.reliable_datagram,
  value);`, the value as it was given, which every client then gets (QW-13.5). The reliable
  datagram has no `allowoverflow`, so a change that does not fit is `SZ_GetSpace`'s fatal error.
  Any other setting sends nothing.
- **QW-9.10** `SV_CheckTimeouts`, each frame, drops a client connected or spawned that has sent
  nothing for `timeout` seconds, 65 unless set: `droptime = realtime - timeout.value;`, a
  float, and `if (cl->netchan.last_received < droptime) { SV_BroadcastPrintf (PRINT_HIGH, "%s
  timed out\n", cl->name); SV_DropClient (cl); cl->state = cs_free; // don't bother with
  zombie state }`. A link's `last_received` is when its last packet was read, or when it was
  set up (QW-12.9).

## QW-10 The player move

**Source:** `QW/client/pmove.c`, `PM_ClipVelocity`, `PM_FlyMove`, `PM_GroundMove`,
`PM_Friction`, `PM_Accelerate`, `PM_AirAccelerate`, `PM_WaterMove`, `PM_AirMove`,
`PM_CatagorizePosition`, `JumpButton`, `CheckWaterJump`, `NudgePosition`, `SpectatorMove`,
`PlayerMove`; `QW/client/pmovetst.c`, `PM_HullForBox`, `PM_PointContents`,
`PM_TestPlayerPosition`, `PM_PlayerMove`; `QW/client/pmove.h`, `physent_t`, `playermove_t`,
`movevars_t` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-10.1** A client's player is moved by its command alone, with no QuakeC and no `SV_Physics`,
  in seconds of its milliseconds, `frametime = pmove.cmd.msec * 0.001;`. The player's box is `vec3_t
  player_mins = {-16, -16, -24};` and `vec3_t player_maxs = {16, 16, 32};`, and the move reads the
  level's `movevars`: `gravity`, `stopspeed`, `maxspeed`, `spectatormaxspeed`, `accelerate`,
  `airaccelerate` (which no move reads), `wateraccelerate`, `friction`, `waterfriction` and the
  client's `entgravity`. `PlayerMove` takes the view's vectors from the angles the player had,
  `AngleVectors (pmove.angles, forward, right, up);`; a spectator then makes `SpectatorMove`
  (QW-10.12) and nothing more. A player's move does these in order:
  - It is nudged out of solid (QW-10.3).
  - It takes the command's angles, `VectorCopy (pmove.cmd.angles, pmove.angles);`.
  - It finds its ground and water (QW-10.6).
  - It checks for a water jump at a waist in water, `if (waterlevel == 2) CheckWaterJump ();`, and
    ends a water jump once falling, `if (pmove.velocity[2] < 0) pmove.waterjumptime = 0;`.
  - It jumps or releases the button (QW-10.7).
  - It has friction (QW-10.10).
  - It swims at a waist or deeper, `if (waterlevel >= 2) PM_WaterMove ();`, else walks or flies
    (QW-10.8).
  - It finds its ground and water again where it ends.
- **QW-10.2** The move clips against at most `#define MAX_PHYSENTS 32` physents, the world first,
  `physent_t physents[MAX_PHYSENTS]; // 0 should be the world`: a brush model through its hull 1,
  `hull = &pmove.physents[i].model->hulls[1];`, and any other as a box grown by the player's,
  `VectorSubtract (pe->mins, player_maxs, mins); VectorSubtract (pe->maxs, player_mins, maxs);`,
  each moved by the physent's origin. `PM_PlayerMove (start, end)` traces through every physent in
  order and keeps the trace that went least far, `if (trace.fraction < total.fraction)`, its `ent`
  the physent's index, `total.ent = i;`. A trace all in solid starts in solid, `if (trace.allsolid)
  trace.startsolid = true;`. One starting in solid goes nowhere, `if (trace.startsolid)
  trace.fraction = 0;`. With no hit the answer has fraction 1, `ent` -1 and the end.
  `PM_TestPlayerPosition (pos)` is true when `pos` is solid in no physent's hull, `if
  (PM_HullPointContents (hull, hull->firstclipnode, test) == CONTENTS_SOLID) return false;`.
  `PM_PointContents (p)` is the world's hull 0 at `p`, with a current kept as itself. A node number
  outside its hull fails, `Sys_Error ("PM_HullPointContents: bad node number");`, and in a trace
  `Sys_Error ("PM_RecursiveHullCheck: bad node number");`.
- **QW-10.3** `NudgePosition` keeps the origin it started with as the base. It tries the base and
  its 26 neighbours an eighth of a unit away, `static int sign[3] = {0, -1, 1};`, with z slowest,
  then x, then y, `pmove.origin[0] = base[0] + (sign[x] * 1.0/8);`. It takes the first where the
  player fits. When none does the base stays, `VectorCopy (base, pmove.origin);`. Its truncation of
  the origin to eighths, `pmove.origin[i] = ((int)(pmove.origin[i]*8)) * 0.125;`, is overwritten
  before it is read, and is not modelled.
- **QW-10.4** `PM_FlyMove` makes up to four traces, `numbumps = 4;`, each along the time left.
  A trace starting in solid stops the player dead, `VectorCopy (vec3_origin, pmove.velocity);
  return 3;`; one that moved takes the player to its end and forgets the planes; one that went
  the whole way ends the move. A hit is touched, `pmove.touchindex[pmove.numtouch] = trace.ent;`,
  the time left shrinks, `time_left -= time_left * trace.fraction;`, and its plane is added,
  past `#define MAX_CLIP_PLANES 5` stopping the player dead. The velocity is the first velocity
  clipped to a plane, `PM_ClipVelocity (original_velocity, planes[i], pmove.velocity, 1);`, that
  heads into none of the others; with none, two planes slide along their crease,
  `CrossProduct (planes[0], planes[1], dir);`, and more stop the player. A velocity turned
  against the first one stops the player, `if (DotProduct (pmove.velocity, primal_velocity) <=
  0)`, and during a water jump the move ends with the first velocity, `if (pmove.waterjumptime)
  VectorCopy (primal_velocity, pmove.velocity);`. `PM_ClipVelocity` takes the part into the
  plane out of each component and zeroes one within `#define STOP_EPSILON 0.1` of 0, `if (out[i]
  > -STOP_EPSILON && out[i] < STOP_EPSILON) out[i] = 0;`.
- **QW-10.5** `PM_GroundMove` drops the vertical speed, `pmove.velocity[2] = 0;`, does nothing for
  no speed, and moves level to the next spot when the way is clear, `if (trace.fraction == 1)`.
  Otherwise it fly-moves from where it was (the down move). It then does so again from that spot
  raised `#define STEPSIZE 18`, `dest[2] += STEPSIZE;`, and lowered back the same (the up move). One
  of them is taken:
  - A landing on a slope steeper than 0.7, `if ( trace.plane.normal[2] < 0.7) goto usedown;`, takes
    the down move.
  - Otherwise the move that went farther level, `if (downdist > updist)`, wins. The up move keeps
    the down move's vertical speed, `pmove.velocity[2] = downvel[2];`.
- **QW-10.6** `PM_CatagorizePosition` puts the player off the ground when moving up faster than
  180, `if (pmove.velocity[2] > 180) { onground = -1; }`, and otherwise traces a unit down: a
  plane steeper than 0.7 is no ground, any other the physent it hit. On ground, a water jump
  ends and the player moves to the trace's end unless it started in solid; a hit physent other
  than the world is touched, `if (tr.ent > 0)`. The water level is 1 when the feet, `point[2] =
  pmove.origin[2] + player_mins[2] + 1;`, are in liquid, `if (cont <= CONTENTS_WATER)`, 2 at the
  box's middle and 3 at 22 above the origin, `point[2] = pmove.origin[2] + 22;`, the water type
  the feet's.
- **QW-10.7** `JumpButton` does one of these:
  - It does nothing for the dead but hold the button, `if (pmove.dead) { pmove.oldbuttons |=
    BUTTON_JUMP; return; }` with `#define BUTTON_JUMP 2`.
  - It counts a water jump's time down, `pmove.waterjumptime -= frametime;`, to no less than 0.
  - At a waist in liquid it swims up instead, off the ground, at 100 in water, 80 in slime and 50 in
    lava.
  - On the ground with the button released since the last jump it jumps, `pmove.velocity[2] +=
    270;`, and holds the button.

  A command without the button releases it, `pmove.oldbuttons &= ~BUTTON_JUMP;`.
- **QW-10.8** `PM_AirMove` wishes along the view's forward and right made level, `forward[2] =
  0; right[2] = 0;`, cut to `movevars.maxspeed`. On ground it drops the vertical speed,
  accelerates, falls, `pmove.velocity[2] -= movevars.entgravity * movevars.gravity *
  frametime;`, and ground-moves; off it, it air-accelerates, falls the same and fly-moves.
  `PM_Accelerate` does nothing for the dead or in a water jump, and adds up to `accel *
  frametime * wishspeed` along the wish toward the wished speed, `addspeed = wishspeed -
  currentspeed;`. `PM_AirAccelerate` is the same toward at most 30, `if (wishspd > 30) wishspd =
  30;`, still adding by the whole wished speed, `accelspeed = accel * wishspeed * frametime;`.
- **QW-10.9** `PM_WaterMove` wishes along the view's forward and right and the command's up
  move, or with no move drifts down, `wishvel[2] -= 60;`, cut to `movevars.maxspeed` and then to
  seven tenths, `wishspeed *= 0.7;`, and accelerates by `movevars.wateraccelerate`. It then
  traces from the next spot raised `STEPSIZE + 1` down to it, `start[2] += STEPSIZE + 1;`, and
  moves there unless the trace started in solid; otherwise it fly-moves.
- **QW-10.10** `PM_Friction` does nothing in a water jump and, for a speed below 1, stops the player level,
  `if (speed < 1) { vel[0] = 0; vel[1] = 0; return; }`. On ground it doubles friction at a
  drop-off, a trace 34 down from the feet 16 ahead that hits nothing, `if (trace.fraction == 1)
  { friction *= 2; }`. At a waist or deeper in liquid it slows by `speed *
  movevars.waterfriction * waterlevel * frametime`, and else on ground by `control * friction *
  frametime` with the speed no less than `movevars.stopspeed`, to no less than 0.
- **QW-10.11** `CheckWaterJump` does nothing during one or falling faster than 180, `if
  (pmove.velocity[2] < -180) return;`. With a wall 24 ahead level at 8 above the origin, `if
  (cont != CONTENTS_SOLID) return;`, and nothing 24 above that, `if (cont != CONTENTS_EMPTY)
  return;`, the player jumps out, `VectorScale (flatforward, 50, pmove.velocity);
  pmove.velocity[2] = 310; pmove.waterjumptime = 2;`, holding the button.
- **QW-10.12** `SpectatorMove` does these in turn:
  - It stops a speed below 1 and otherwise slows it with half again the ground's friction, `friction
    = movevars.friction*1.5;`.
  - It wishes along the view's forward and right and the command's up move, cut to
    `movevars.spectatormaxspeed`.
  - It accelerates by `movevars.accelerate` as `PM_Accelerate` does.
  - It moves through everything, `VectorMA (pmove.origin, frametime, pmove.velocity,
    pmove.origin);`.

  When it has nothing to add, `if (addspeed <= 0) return;`, it does not move at all.
- **QW-10.13** `onground`, `waterlevel` and `watertype` are pmove.c's globals, `int onground; int
  waterlevel; int watertype;`, so they start as 0 and no level clears them. `SpectatorMove` sets
  none of them. So after a spectator's move `SV_RunCmd` gives its edict what the last move left,
  `sv_player->v.waterlevel = waterlevel; sv_player->v.watertype = watertype;`. With `onground` not
  -1 it sets `FL_ONGROUND` and its `groundentity`,
  `EDICT_TO_PROG(EDICT_NUM(pmove.physents[onground].info))`. That is the edict of the physent place
  `onground` names, which `AddLinksToPmove` filled in this move, `pe->info = NUM_FOR_EDICT(check);`.
  Past this move's physents, it was filled in an earlier one. Before any move that is place 0, whose
  `info` nothing sets, the world.

## QW-11 Running a client's command

**Source:** `QW/server/sv_user.c`, `SV_ExecuteClientMessage`, `SV_PreRunCmd`, `SV_RunCmd`,
`AddLinksToPmove`, `SV_PostRunCmd`, `V_CalcRoll`; `QW/server/sv_send.c`,
`SV_UpdateToReliableMessages`; `QW/client/cl_input.c`, `CL_FinishMove`, `MakeChar`,
`CL_SendCmd` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-11.1** A spawned client's packet carries its string commands, run in the order sent (QW-8),
  and then its move, `case clc_move:`, which for a client not yet spawned does nothing, `if (
  cl->state != cs_spawned ) break;`, and while the server is paused runs nothing. Else
  `SV_PreRunCmd` forgets the entities touched, `memset(playertouch, 0, sizeof(playertouch));`, the
  command runs (QW-11.2), and `SV_PostRunCmd` follows (QW-11.4). A local client loses no packet, so
  `net_drop` is 0 and only the newest command runs, `SV_RunCmd (&newcmd);`. Not id's: the command is
  the one the oracle's client sends (`oracles/qwsv/qwsv.c`, `send_cmd`, after `CL_FinishMove`):
  - Before its first `soundlist` of a level it is empty, `memset(cmd, 0, sizeof(*cmd));`.
  - From then it is empty for its first two moves, `if (++cl->movemessages > 2)`.
  - Then it has its frame in whole milliseconds with the frame cut to 0.2 seconds, `int ms =
    (int)(host_frametime * 1000);`.
  - Its angles are kept to 16 bits, `((int)(a * 65536.0 / 360) & 65535) * (360.0 / 65536.0)`.
  - Its moves are kept to `MakeChar`'s steps, `i &= ~3;` within 127 times 4 either way.

  It goes to the server as QW-11.5 says.
- **QW-11.2** `SV_RunCmd` runs a command of more than 50 milliseconds as two halves, `if
  (cmd.msec > 50) { oldmsec = ucmd->msec; cmd.msec = oldmsec/2;`, the second with no impulse,
  `cmd.impulse = 0;`. Otherwise the player takes the command's view unless `fixangle` is set, its
  buttons, `sv_player->v.button0 = ucmd->buttons & 1; sv_player->v.button2 = (ucmd->buttons &
  2)>>1;`, and an impulse that is not 0. A living player's body follows the view,
  `sv_player->v.angles[PITCH] = -sv_player->v.v_angle[PITCH]/3;`, unless `fixangle` is set, and
  leans, `V_CalcRoll (sv_player->v.angles, sv_player->v.velocity)*4`, by the side speed against
  `cl_rollspeed` up to `cl_rollangle`. The frame is the command's, `host_frametime = ucmd->msec *
  0.001;`, at most 0.1, and a player, not a spectator, runs `PlayerPreThink` and its think with
  `frametime`, `time` and `self` set, `PR_ExecuteProgram (pr_global_struct->PlayerPreThink);
  SV_RunThink (sv_player);`. Then the player moves (QW-10) from its box's place, `pmove.origin[i]
  = sv_player->v.origin[i] + (sv_player->v.mins[i] - player_mins[i]);`, its velocity, its view,
  its `teleport_time` as the water jump's time, dead when its health is not above 0, and its
  client's buttons held, gravity and speed limit (QW-11.4). After it the client keeps the
  buttons, the player its `teleport_time`, `waterlevel` and `watertype`, `FL_ONGROUND` and its
  `groundentity` the ground physent's edict, its origin, velocity and view, `VectorCopy
  (pmove.angles, sv_player->v.v_angle);`, the command's whatever `fixangle`, so `fixangle` keeps
  only the body's angles. A player, not a
  spectator, is linked with its triggers touched, `SV_LinkEdict (sv_player, true);`, and each
  physent it touched with a `touch` runs it once a command, `if (!ent->v.touch ||
  (playertouch[n/8]&(1<<(n%8)))) continue;`, with `self` the physent's edict and `other` the
  player.
- **QW-11.3** The physents are the world, `pmove.physents[0].model = sv.worldmodel;`, and then some
  of the edicts linked in the area nodes, as `AddLinksToPmove` walks the nodes from the top. Each is
  an edict that meets these:
  - It is solid, `SOLID_BSP`, `SOLID_BBOX` or `SOLID_SLIDEBOX`.
  - It is not the player or what it owns, `if (check->v.owner == pl) continue;`.
  - Its bounds reach within 256 of the player's origin, `pmove_mins[i] = pmove.origin[i] - 256;`.

  There are up to `MAX_PHYSENTS`, `if (pmove.numphysent == MAX_PHYSENTS) return;`. A node's children
  are walked when the box reaches past its plane on each side, the front first, `if (
  pmove_maxs[node->axis] > node->dist ) AddLinksToPmove ( node->children[0] );`. A `SOLID_BSP` edict
  is its model, `pe->model = sv.models[(int)(check->v.modelindex)];`, and any other its `mins` and
  `maxs`. The server's `sv.models` holds only the world and its brush submodels, `sv.models[i+1] =
  Mod_ForName (localmodels[i], false);`. So for any other index the entry is `NULL` and the move
  clips it as a box, `if (pe->model) hull = &pmove.physents[i].model->hulls[1]; else {
  VectorSubtract (pe->mins, player_maxs, mins);`. The box is the bounds that physent's place in the
  global `pmove` last held from a box edict, in any earlier move or level, all zero until one has.
  An index past the end of `sv.models`, which id reads out of bounds, is taken as `NULL` too.
- **QW-11.4** `SV_PostRunCmd` runs a player's `PlayerPostThink`, then the missile it made,
  `SV_RunNewmis ();`, with `time` and `self` set, or a spectator's `SpectatorThink` when the progs
  has one. A client's speed limit and gravity scale start as `sv_maxspeed` and 1 when it spawns. As
  the frame's messages are sent, each spawned client takes them from its edict's `gravity` and
  `maxspeed` when the progs has those fields, `val = GetEdictFieldValue(ent, "gravity"); if (val &&
  host_client->entgravity != val->_float)`. They are for its next command.
- **QW-11.5** The move is the unreliable part of the client's packet, `CL_SendCmd`: `clc_move` is,
  in order:
  - a check byte;
  - the loss, `MSG_WriteByte (&buf, (byte)lost);`, which the oracle's client sends as 0;
  - the commands of its sequences two and one before and its own, kept by sequence `& UPDATE_MASK`
    and 0 before any is kept.

  Each command is written by `MSG_WriteDeltaUsercmd`:
  - a byte of the bits of what differs from the one before, `nullcmd` for the first: `CM_ANGLE1` 1,
    `CM_ANGLE3` 2, `CM_FORWARD` 4, `CM_SIDE` 8, `CM_UP` 16, `CM_BUTTONS` 32, `CM_IMPULSE` 64 and
    `CM_ANGLE2` 128, an angle compared exactly, `if (cmd->angles[0] != from->angles[0])`;
  - each such angle, `MSG_WriteShort (sb, (int)(f*65536/360) & 65535);` in float;
  - each move a short, the buttons and the impulse a byte, and `msec`.

  The check byte is `COM_BlockSequenceCRCByte` of the bytes after it with the client's
  `outgoing_sequence`: the low byte of `CRC_Block` of at most 60 of them, `if (length > 60) length =
  60;`, followed by four bytes of `chktbl` from `p = chktbl + (sequence % (sizeof(chktbl) - 8));`,
  `(sequence & 0xff) ^ p[0]`, `p[1]`, `((sequence>>8) & 0xff) ^ p[2]` and `p[3]`. `chktbl` is
  declared `static byte chktbl[1024 + 4]`, but its initializer gives 512 bytes and the four zeros of
  `// map checksum goes here`, so every byte from 512 on is 0. The server reads the check byte, the
  loss into `cl->lossage`, and the three commands with `MSG_ReadDeltaUsercmd`, each over the one
  before. It reads an angle as `MSG_ReadShort() * (360.0/65536)` from a signed short. For a spawned
  client it takes the check byte of the bytes it read after the sent one with its
  `incoming_sequence`. When the two differ it prints `Con_DPrintf ("Failed command checksum for
  %s(%d) (%d != %d)\n", cl->name, cl->netchan.incoming_sequence, checksum, calculatedChecksum);` and
  reads no more of the packet, `return;`. The move does not run and `lastcmd` is kept. `Con_DPrintf`
  prints only with `developer` set, `if (!developer.value) return;`. The modelled client and server
  take the byte over the same bytes and sequence, so the check passes for every packet it sends.
- **QW-11.6** `SV_ExecuteClientMessage` reads the client's packet message by message after
  `cl->delta_sequence = -1; // no delta unless requested`. Before each, a read past the end of the
  packet, `if (msg_badread)`, prints `"SV_ReadClientMessage: badread\n"` and drops the client,
  `SV_DropClient (cl); return;`; at the end, `if (c == -1) break;`, the packet is done. A byte that
  is no client message prints `"SV_ReadClientMessage: unknown command char\n"` and drops the client.
  The messages are:
  - `clc_nop` is nothing.
  - `clc_delta` keeps its byte as the frame the entities are sent as a delta from (QW-13.14).
  - `clc_move` (QW-11.5) keeps its loss in `cl->lossage` whether or not the client has spawned. A
    second in one packet ends it, `if (move_issued) return;`.
  - `clc_stringcmd` runs `SV_ExecuteUserCommand` of its string (QW-13.2).
  - `clc_tmove`'s three coordinates become a spectator's origin, linked, `if
    (host_client->spectator)`, and are passed over for a player.
  - `clc_upload`, `SV_NextUpload`, may come with no upload asked for, `if
    (!*host_client->uploadfn)`, which only the operator's `snap` asks (QW-18.2, QW-18.3). It then
    prints `"Upload denied\n"` to the client and stuffs `stopul`, `ClientReliableWrite_Begin
    (host_client, svc_stufftext, 8);`. It passes over the rest, `size = MSG_ReadShort ();
    MSG_ReadByte (); msg_readcount += size;`. A negative size passes over nothing.
- **QW-11.7** A spawned client's move, unless paused, runs the commands of the packets lost before
  it, `net_drop`, when fewer than 20 were lost, `if (net_drop < 20)`:
  - It runs its last command for each lost past two, `while (net_drop > 2) { SV_RunCmd
    (&cl->lastcmd); net_drop--; }`.
  - It runs the oldest of the three for a second lost and the older for the first, `if (net_drop
    > 1) SV_RunCmd (&oldest); if (net_drop > 0) SV_RunCmd (&oldcmd);`.

  Then it runs the newest, `SV_RunCmd (&newcmd);`. All are between one `SV_PreRunCmd` and
  `SV_PostRunCmd`.
- **QW-11.8** The server reads its client's packet as `MSG_Read*` reads `net_message`: a read
  past the end sets `msg_badread` and returns -1, `if (msg_readcount+1 > net_message.cursize) {
  msg_badread = true; return -1; }`, leaving the count where it was. A move cut short so reads
  -1 for each byte past the end, every bit of a command set, `(byte)MSG_ReadByte ()` 255 for the
  check byte and the loss, and its check byte covers only the bytes there were,
  `MSG_GetReadCount() - checksumIndex - 1`. `MSG_ReadString` stops at a NUL, at `MSG_ReadChar`'s
  -1, which a byte 255 is too, or at the end, at most 2047 bytes, `while (l <
  sizeof(string)-1)`; `MSG_ReadCoord` is `MSG_ReadShort() * (1.0/8)`.

## QW-12 Connections and the netchan

**Source:** `QW/client/net_chan.c`, `Netchan_Setup`, `Netchan_CanPacket`, `Netchan_CanReliable`,
`Netchan_Transmit`, `Netchan_Process`; `QW/client/common.c`, `SZ_GetSpace`, `SZ_Clear`;
`QW/server/sv_nchan.c`, `ClientReliableCheckBlock`, `ClientReliable_FinishWrite`;
`QW/server/sv_main.c`, `SV_CalcPing`, `SV_DropClient`, `SV_CheckTimeouts`;
`QW/server/sv_user.c`, `SV_ExecuteClientMessage`; `QW/server/sv_send.c`,
`SV_SendClientMessages` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **QW-12.1** A client slot is free, connected, spawned or a zombie, `client_t`'s `state`.
  `SVC_DirectConnect` connects a free slot and sets up its netchan, `Netchan_Setup`; `begin`
  spawns a connected client (QW-8.3); `SV_DropClient` makes a connected or spawned client a
  zombie, `drop->state = cs_zombie;`, which `SV_CheckTimeouts` frees once more than `zombietime`
  has passed (QW-9.7). A zombie's link stays until then: its packets are read and answered
  but never run (QW-13.1).
- **QW-12.2** `Netchan_Process` discards a packet whose sequence is not past the last one read,
  `if (sequence <= (unsigned)chan->incoming_sequence)`, so a new channel's first packet,
  sequence 0, is never read. A packet read frees the reliable message waiting when it
  acknowledges it, `if (reliable_ack == (unsigned)chan->reliable_sequence) chan->reliable_length = 0;`,
  and one carrying a reliable message flips the sequence the other side is told,
  `chan->incoming_reliable_sequence ^= 1;`.
- **QW-12.3** `Netchan_Transmit (chan, length, data)` fails with nothing sent for an overflowed
  message, `chan->fatal_error = true;`. The waiting reliable message goes again when the other side
  has acknowledged a later packet without it, `if (chan->incoming_acknowledged >
  chan->last_reliable_sequence && chan->incoming_reliable_acknowledged != chan->reliable_sequence)`,
  and when none waits the message written since becomes the reliable message, `memcpy
  (chan->reliable_buf, chan->message_buf, chan->message.cursize);` and `chan->message.cursize = 0;`.
  A packet is its 8-byte header, the reliable message when sent and the unreliable part when it fits
  after it, `if (send.maxsize - send.cursize >= length)`. It takes its size times the rate from the
  choke: `chan->cleartime = realtime + send.cursize*chan->rate;` when the choke is clear and
  `chan->cleartime += send.cursize*chan->rate;` otherwise. A paused server's choke is cleared after
  every packet, `if (ServerPaused()) chan->cleartime = realtime;`. The rate starts as `chan->rate =
  1.0/2500;`. A client's packet header is 10 bytes, `MSG_WriteShort (&send, cls.qport);`, which
  changes nothing the server keeps.
- **QW-12.4** `Netchan_CanPacket` lets a packet go while what was sent ends less than 200
  bytes' time ahead, `#define MAX_BACKUP 200` and `if (chan->cleartime < realtime +
  MAX_BACKUP*chan->rate) return true;`, and `Netchan_CanReliable` also needs no reliable
  message waiting, `if (chan->reliable_length) return false;`.
- **QW-12.5** A write past the end of a buffer that may overflow empties it and marks it,
  `Sys_Printf ("SZ_GetSpace: overflow\n");` and `SZ_Clear (buf); buf->overflowed = true;`, then
  writes. One longer than the whole buffer fails, `Sys_Error ("SZ_GetSpace: %i is > full buffer
  size", length);`. So does any write past the end of a buffer that may not overflow. `SZ_Clear`
  empties a buffer and takes away its mark, `buf->cursize = 0; buf->overflowed = false;`. A client's
  reliable message holds `MAX_MSGLEN`, 1450 bytes, and may overflow.
- **QW-12.6** A reliable write of up to `maxsize` bytes may not fit in the message, `if
  (cl->num_backbuf || cl->netchan.message.cursize > cl->netchan.message.maxsize - maxsize - 1)`. It
  then goes to a backbuffer of 1450 bytes, a new one when the last cannot take it, and every write
  after it goes there too. Past the fourth, `if (cl->num_backbuf == MAX_BACK_BUFFERS)`, the message
  is marked overflowed and the last backbuffer emptied. A backbuffer that overflows marks the
  message, `if (cl->backbuf.overflowed)` and `cl->netchan.message.overflowed = true;`. As the
  frame's messages are sent the oldest backbuffer moves into the message when it fits with room to
  spare, `if (c->netchan.message.cursize + c->backbuf_size[0] < c->netchan.message.maxsize)`, and
  the last left is written to again as `memset` leaves it, unable to overflow. The signon replies
  (QW-13.8) drop the backbuffers and empty the message, `host_client->num_backbuf = 0;
  SZ_Clear(&host_client->netchan.message);`.
- **QW-12.7** Reading a client's packet, `SV_ExecuteClientMessage` times the frame it
  acknowledges, `frame->ping_time = realtime - frame->senttime;`, takes the client's sequence as
  the reply's, `if (cl->netchan.incoming_sequence >= cl->netchan.outgoing_sequence)
  cl->netchan.outgoing_sequence = cl->netchan.incoming_sequence; else cl->send_message =
  false;`, stamps the reply's frame, `senttime = realtime;` and `ping_time = -1;`, and keeps the
  server's time, `cl->localtime = sv.time;`. `SV_CalcPing` is the mean of the 64 frames' times
  above 0, in milliseconds, truncated, `ping /= count; return ping*1000;`, and 9999 with none;
  it is `infokey`'s `ping` (QW-9.6).
- **QW-12.8** Every message is written with `MSG_Write*`, little-endian: `MSG_WriteChar` and
  `MSG_WriteByte` a byte, `MSG_WriteShort` two, `MSG_WriteLong` four, `MSG_WriteFloat` the
  float's four, `MSG_WriteString` the text and its NUL, `MSG_WriteCoord` `(int)(f*8)` as a
  short and `MSG_WriteAngle` `(int)(f*256/360) & 255` as a byte, the float multiplied before
  it is truncated. Not id's: the simulation writes each message whole and then into its buffer
  in one `SZ_Write`, where id's writes it piece by piece. The two differ only in what a buffer
  that overflowed in the middle of a message holds, and such a buffer is emptied or never sent
  (QW-12.5, QW-13.9).
- **QW-12.9** `Netchan_Setup` keeps the other side's address and `chan->last_received = realtime;`.
  Each packet read, past the checks of QW-12.2, moves the channel's statistics on, in double:
  `chan->frame_latency = chan->frame_latency*OLD_AVG +
  (chan->outgoing_sequence-sequence_ack)*(1.0-OLD_AVG);` and `chan->frame_rate =
  chan->frame_rate*OLD_AVG + (realtime-chan->last_received)*(1.0-OLD_AVG);`, `#define OLD_AVG 0.99`,
  each stored as a float, then `chan->good_count += 1;` and `chan->last_received = realtime;`; a gap
  in the sequences, `net_drop = sequence - (chan->incoming_sequence+1); if (net_drop > 0)`, first
  adds one to `chan->drop_count`. `Netchan_Init` registers `showpackets` and `showdrop`, each `"0"`.
  With `showpackets` not 0:
  - `Netchan_Transmit` prints `"--> s=%i(%i) a=%i(%i) %i\n"` of the outgoing sequence, whether the
    reliable message went, the incoming sequence, its reliable bit and the packet's size.
  - `Netchan_Process` prints `"<-- s=%i(%i) a=%i(%i) %i\n"` of the packet's sequence and reliable
    bit, the acknowledgement, its reliable bit and the packet's size.

  With `showdrop` not 0 a packet not past the last read prints `"%s:Out of order packet %i at %i\n"`
  and a gap `"%s:Dropped %i packets at %i\n"`, each of the other side's address, `NET_AdrToString`.
  An overflowed message always prints `"%s:Outgoing message overflow\n"`. Each is a `Con_Printf`:
  the server's goes to its console, or a redirect (QW-13.2), and the client's to its console.

## QW-13 What the server sends its clients

**Source:** `QW/server/sv_send.c`, `Con_Printf`, `SV_FlushRedirect`, `SV_EndRedirect`,
`SV_PrintToClient`, `SV_ClientPrintf`, `SV_BroadcastPrintf`, `SV_Multicast`, `SV_StartSound`,
`SV_FindModelNumbers`, `SV_WriteClientdataToMessage`, `SV_UpdateClientStats`,
`SV_SendClientDatagram`, `SV_UpdateToReliableMessages`, `SV_SendClientMessages`;
`QW/server/sv_ents.c`, `SV_AddNailUpdate`, `SV_EmitNailUpdate`, `SV_WriteDelta`,
`SV_EmitPacketEntities`, `SV_WritePlayersToClient`, `SV_WriteEntitiesToClient`;
`QW/server/sv_main.c`, `SV_FullClientUpdate`, `SV_FullClientUpdateToClient`, `SV_ReadPackets`;
`QW/server/sv_user.c`, `SV_New_f`, `SV_Soundlist_f`, `SV_Modellist_f`, `SV_PreSpawn_f`,
`SV_Spawn_f`, `SV_Begin_f`, `SV_SetInfo_f`, `SV_ExecuteUserCommand`; `QW/server/sv_init.c`,
`SV_CalcPHS`, `SV_CheckModel`; `QW/server/pr_cmds.c`, `PF_bprint`, `PF_sprint`,
`PF_centerprint`, `PF_stuffcmd`, `PF_lightstyle`, `PF_dprint`, `PF_Write*`, `PF_multicast`;
`QW/client/common.c`, `MSG_WriteDeltaUsercmd`, `Info_RemovePrefixedKeys`, `Info_Print`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The simulation writes the bytes id's server writes, into the same buffers. Their sizes decide when
the rate choke lets a packet go (QW-12.4), and so in which frame a datagram takes a player's
`fixangle` and damage (QW-13.6). A client reads them to play.

### Behaviour

- **QW-13.1** Not id's: once connected, the oracle's client sends a packet every frame before the
  server's, `send_cmd`, with the string commands it wrote since on its reliable message and its
  move, and reads the server's packets after the frame, `Netchan_Process`. `SV_ReadPackets` reads a
  client's packet through `Netchan_Process` (QW-12.2) and marks the client for a reply,
  `cl->send_message = true;`. It then runs it unless the client is a zombie, `if (cl->state !=
  cs_zombie) SV_ExecuteClientMessage (cl);`: the ping (QW-12.7), the string commands, then the move
  (QW-11.1). After that the move is the client's last, `cl->lastcmd = newcmd; cl->lastcmd.buttons =
  0;`.
- **QW-13.2** `SV_ExecuteUserCommand` runs the command of `ucmds` its first word names, or prints
  `"Bad user command: %s\n"`, with the console's prints gathered, `SV_BeginRedirect
  (RD_CLIENT);`, in `outputbuf`, `char outputbuf[8000];`, which a print that would not fit sends
  first, `if (strlen (msg) + strlen(outputbuf) > sizeof(outputbuf) - 1) SV_FlushRedirect ();`.
  `SV_EndRedirect` sends what was gathered, even nothing, `ClientReliableWrite_Begin
  (host_client, svc_print, strlen(outputbuf)+3);`. `dprint` is a console print,
  `Con_Printf("%s",s);`, and so is the drop's `"Client %s removed\n"`; outside a user command no
  client sees one. `setinfo` with no words prints `"User info settings:\n"` and `Info_Print` of
  the userinfo, each key padded to 20 bytes and its value on the same line, `"MISSING VALUE\n"`
  for a key the text ends after; with other than two it prints its usage.
- **QW-13.3** A print to a client is `svc_print`, its level and the text, `strlen(string)+3`
  bytes, sent when the level is not below the client's `msg`, `if (level < cl->messagelevel)
  return;`. `SV_BroadcastPrintf` prints to every slot not free, zombies too, `if (!cl->state)
  continue;`. `bprint` broadcasts; `sprint` prints to its client and `centerprint` sends
  `svc_centerprint` and the text, `2 + strlen(s)` bytes, each to an edict 1 to 32 or else prints
  `"tried to sprint to a non-client\n"`, `if (entnum < 1 || entnum > MAX_CLIENTS)`. An edict in
  that range is `svs.clients[entnum-1]` whether its slot is in use or not, so one past
  `maxclients` prints nothing and its bytes go to a client nothing reads; `stuffcmd` sends `svc_stufftext` and the text, but
  for `disconnect` (QW-3.9). `lightstyle` sends `svc_lightstyle`, the style and the text,
  `strlen(val)+3` bytes, to every spawned client once the server is active, `if (sv.state !=
  ss_active) return;`. A `Write*` to `MSG_ONE` (QW-3.10) checks and writes its own bytes:
  `ClientReliableCheckBlock(cl, 1)` for a byte, char or angle, 2 for a short, coordinate or
  entity, 4 for a long and `1+strlen(s)` for a string.
- **QW-13.4** `SV_Multicast (origin, to)` sends what the multicast buffer holds to each spawned
  client whose leaf, `leafnum = leaf - sv.worldmodel->leafs - 1;`, has its bit in the row of the
  origin's leaf, `mask = sv.pvs + leafnum * 4*((sv.worldmodel->numleafs+31)>>5);`. The row is:
  - the PVS's for `MULTICAST_PVS`;
  - the PHS's for `MULTICAST_PHS`, where a client within 1024 units is in range whatever its leaf,
    `if (Length(delta) <= 1024) goto inrange;`;
  - row 0, every leaf's, for `MULTICAST_ALL`.

  The `_R` kinds go to the reliable message, `ClientReliableCheckBlock(client,
  sv.multicast.cursize);`, the others to the client's datagram. `SV_CalcPHS` makes each leaf's PHS
  row its PVS row with the PVS row of each leaf it sees OR-ed in, `index = ((j<<3)+k+1); if (index
  >= num) continue;`. A client in leaf 0 reads bit 7 of the byte before the row, `mask[leafnum>>3] &
  (1<<(leafnum&7))` with `leafnum` -1. That is the last byte of the row before, as the rows are one
  block, `sv.pvs = Hunk_Alloc (rowbytes*num);`. For row 0 it is the last byte of the block's header,
  which is 0: `Hunk_Alloc` is `Hunk_AllocName (size, "unknown")`, whose header, `int sentinal; int
  size; char name[8];`, is cleared, `memset (h, 0, size);`, before the seven letters go in, and the
  block follows it, `return (void *)(h+1);`. `SV_StartSound` sends a precached sound, else prints
  `"SV_StartSound: %s not precacheed\n"`. It sends it as `svc_sound`:
  - the channel short;
  - a volume byte when it is not 255, and an attenuation byte when it is not 1;
  - the sound and three coordinates, from the entity's origin or a brush entity's centre, `if
    (entity->v.solid == SOLID_BSP)`.

  It goes to the PHS. It goes to all for a channel with 8 set, reliably, or with `sv_phs` 0, `if
  ((channel & 8) || !sv_phs.value)`. The sound is written to the multicast buffer, `MSG_WriteByte
  (&sv.multicast, svc_sound);`, after whatever QuakeC wrote there with `MSG_MULTICAST`, and
  `SV_Multicast` sends the whole buffer, `ClientReliableWrite_SZ(client, sv.multicast.data,
  sv.multicast.cursize);` or `SZ_Write (&client->datagram, sv.multicast.data,
  sv.multicast.cursize);`, then clears it, `SZ_Clear (&sv.multicast);`.
- **QW-13.5** `SV_UpdateToReliableMessages` sends these for each spawned client:
  - It sends everyone its details when it has just connected, `if (host_client->sendinfo)`, to the
    server's reliable datagram. They are `SV_FullClientUpdate`'s 24 bytes and its userinfo without
    the keys starting `_`, `Info_RemovePrefixedKeys (info, '_');`.
  - It sends its frags to every connected or spawned client when they changed, `if
    (host_client->old_frags != host_client->edict->v.frags)`, 4 bytes each.
  - It sends it its gravity scale and speed limit, 5 bytes each, when they changed (QW-11.4).

  Then each connected or spawned client gets the reliable datagram,
  `ClientReliableCheckBlock(client, sv.reliable_datagram.cursize);`, and each spawned one the
  datagram, unless it overflowed, and both are emptied. `SV_DropClient` sends the dropped client's
  details, its userinfo now empty, to the reliable datagram.
- **QW-13.6** `SV_SendClientDatagram` builds a message of `MAX_DATAGRAM`, 1450 bytes, emptied when
  it overflows. It holds in order:
  - the chokes since the last, 2 bytes, `if (client->chokecount)`, then 0;
  - the damage taken, 9 bytes, `if (ent->v.dmg_take || ent->v.dmg_save)`, then both 0;
  - a set view angle, 4 bytes, `if ( ent->v.fixangle )`, then 0;
  - the players.

  A player is each spawned client: itself always and another player when it touches a leaf of the
  fat PVS at the client's eye. It takes:
  - 11 bytes, 2 more for each velocity axis not 0, and a byte each for a model not the player's, a
    skin and effects not 0;
  - for a spectator, its velocity alone, `pflags &= PF_VELOCITY1 | PF_VELOCITY2 | PF_VELOCITY3;`;
  - for the client itself, its own weapon frame when not 0;
  - for another, its time and last command, `MSG_WriteDeltaUsercmd (msg, &nullcmd, &cmd);`: a bits
    byte, 2 bytes for each angle and move not 0 and a `msec` byte, a dead player's pitch 0 and yaw
    its own.

  Then comes `svc_packetentities`, for each entity from 33 with a model touching a leaf of the PVS,
  up to 64. Each is its delta from its baseline:
  - 2 bytes;
  - a byte of low bits when an angle 1 or 3, the model, colormap, skin or effects differs, `if (bits
    & 511)`;
  - a byte for each of those and the frame that differs;
  - 2 for each axis more than 0.1 away and 1 for each angle that differs.

  It fails for one numbered 512 or more, `SV_Error ("Entity number >= 512");`. Then come 2 bytes.
  Then come the nails, `progs/spike.mdl` and `progs/s_spike.mdl`, up to 32, 2 bytes and 6 for each.
  Then the client's datagram unless it overflowed, which is emptied; the stats when the netchan can
  take a reliable message, `if (Netchan_CanReliable (&client->netchan)) SV_UpdateClientStats
  (client);` (QW-13.7); and the packet.
- **QW-13.7** `SV_UpdateClientStats` sends each stat that changed since it was last sent on the
  client's reliable message. It is `ClientReliableWrite_Begin(client, svc_updatestat, 3);` for 0 to
  255 and `ClientReliableWrite_Begin(client, svc_updatestatlong, 6);` for any other. The stats are:
  - health and the weapon model's index;
  - `currentammo`, armour and the four ammunitions;
  - the weapon but for a spectator;
  - the items with the server flags above bit 28, `(int)ent->v.items |
    ((int)pr_global_struct->serverflags << 28)`.

  A weapon model not precached fails, `SV_Error ("SV_ModelIndex: model %s not precached", name);`.
- **QW-13.8** The signon replies write to the client's message itself. `new`, for a client not
  spawned: `svc_serverdata`, 50 bytes with the game directory, `*gamedir` or `qw`, and the level's
  name, `svc_cdtrack`, 2 bytes, and `fullserverinfo "<info>"\n`. `soundlist <count> <n>` and
  `modellist`: 2 bytes, each name after entry `n` while the message holds less than 725 bytes,
  `host_client->netchan.message.cursize < (MAX_MSGLEN/2)`, then 2; an `n` below 0 sends no name.
  `prespawn <count> <buf>`: signon buffer `buf`, the first for one past the last, and `cmd spawn
  <count> 0\n` after the last or `cmd prespawn <count> <next>\n`. `spawn` empties the message,
  `SZ_Clear (&host_client->netchan.message);`, then writes these:
  - for every one of the 32 slots from `n` its details, checked as `24 + strlen(client->userinfo)`;
  - the 64 lightstyles, checked as `3 + (sv.lightstyles[i] ? strlen(sv.lightstyles[i]) : 1)`;
  - four level stats of 6 bytes and `skins`, 8 bytes.

  The sent stats are then forgotten. Each of these but `new` does nothing for a client not connected
  but print `"<command> not valid -- allready spawned\n"`, and for another level prints
  `"SV_<Command>_f from different level\n"` and runs `new`; `spawn` past the clients prints
  `"SV_Spawn_f invalid client start\n"` and runs `new`. `begin` from another level prints
  `"SV_Begin_f from different level\n"`. After `begin`'s QuakeC, the server prints to everyone `"%s
  WARNING: non standard player/eyes model detected\n"` when the userinfo's `pmodel` or `emodel` is
  not the CRC of `progs/player.mdl` or `progs/eyes.mdl`, `SV_CheckModel`, and on a paused server
  sends the pause and prints `"Server is paused.\n"`. The CRCs are taken as the level loads,
  `sv.model_player_checksum = SV_CheckModel("progs/player.mdl");`, from `buf = (byte
  *)COM_LoadStackFile (mdl, stackbuf, sizeof(stackbuf)); crc = CRC_Block(buf, com_filesize);`. A
  game without one of the models has `COM_FOpenFile` set `com_filesize = -1;` and `COM_LoadFile`
  return `NULL`, so `CRC_Block`'s `while (count--)` reads through the null pointer and the server
  crashes: the simulation refuses to load the level, naming the model. `prespawn` for buffer 0,
  after the buffer is chosen, checks the client's map, `check = atoi(Cmd_Argv(3));`. This is with
  `sv_mapcheck` set, its default 1, for a check that is neither of the map's checksums (QW-7.5), `if
  (sv_mapcheck.value && check != sv.worldmodel->checksum && check != sv.worldmodel->checksum2)`. It
  prints to the client `"Map model file does not match (%s), %i != %i/%i.\n"` and `"You may need a
  new version of the map, or the proper install files.\n"`, with `sv.modelname`, the check and the
  two checksums. It drops it, `SV_DropClient (host_client);`, before any reply. The oracle's client
  sends the map's `checksum2`.
- **QW-13.9** `SV_SendClientMessages`, after `SV_UpdateToReliableMessages`, does these for each slot
  not free:
  - It drops a client `stuffcmd` marked.
  - It moves a backbuffer (QW-12.6).
  - It drops a client whose message overflowed, after printing `"%s overflowed\n"` to everyone, and
    lets its last packet through, `c->send_message = true; c->netchan.cleartime = 0;`.

  Then, for a client whose packet was read this frame, it does one of these:
  - Unless paused, it counts a choke when no packet may go, `if (!sv.paused && !Netchan_CanPacket
    (&c->netchan))` and `c->chokecount++;`.
  - Else it sends a spawned client its datagram (QW-13.6) and any other its reliable message alone,
    `Netchan_Transmit (&c->netchan, 0, NULL);`.
- **QW-13.10** The rest of `ucmds`, `QW/server/sv_user.c`, each run as QW-13.2 says. `drop`,
  `SV_Drop_f`: the redirect ended, `SV_EndRedirect ();`, so the command's own prints go to the
  console; for a player `"%s dropped\n"` to everyone; then `SV_DropClient` (QW-9.7). `pings`,
  `SV_Pings_f`: for each spawned client, `svc_updateping` and `svc_updatepl` to the client, each
  `ClientReliableWrite_Begin (host_client, ..., 4)`. `rate`, `SV_Rate_f`: with other than one
  word after it, `"Current rate is %i\n"`, `(int)(1.0/host_client->netchan.rate + 0.5)`; else
  `rate = atoi(Cmd_Argv(1));` kept to 500 to 10000, `"Net rate set to %i\n"`, and
  `host_client->netchan.rate = 1.0/rate;`. `kill`, `SV_Kill_f`: `"Can't suicide -- allready
  dead!\n"` for `if (sv_player->v.health <= 0)`, else `ClientKill` with `time` the server's
  and `self` the player. `pause`, `SV_Pause_f`: `"Pause not allowed.\n"` with `pausable` 0,
  `"Spectators can not pause.\n"` for a spectator, else `SV_TogglePause` (QW-9.7) of the message
  chosen before the toggle, `if (sv.paused) sprintf (st, "%s paused the game\n", ...); else
  sprintf (st, "%s unpaused the game\n", ...);`, so pausing says "unpaused". `msg`, `SV_Msg_f`:
  with other than one word after it, `"Current msg level is %i\n"`; else `messagelevel =
  atoi(Cmd_Argv(1));` and `"Msg level set to %i\n"` at `PRINT_HIGH`, which a level above 2 no
  longer sends. Each of these prints is `SV_ClientPrintf`, not the redirect. `serverinfo`,
  `SV_ShowServerinfo_f`: `Info_Print (svs.info);` (QW-13.2). `snap`, `SV_NoSnap_f`, is
  QW-18.8.
- **QW-13.11** `say` and `say_team`, `SV_Say (team)`, do nothing with no word after the command. The
  text is, in order:
  - `"[SPEC] %s: "` for a spectator with `sv_spectalk` 0 or saying to its team, `"(%s): "` to a team
    and `"%s: "` else;
  - `Cmd_Args()`, without its first byte and its last when it starts with `"`;
  - `"\n"`.

  Flooding is checked with `fp_messages`, 4 unless the server console's `floodprot` changes it
  (QW-23.8), and unless the server is paused. Each text is at `PRINT_CHAT`, 3:
  - A client whose `lockedtill` is later than `realtime` is told `"You can't talk for %d more
    seconds\n"`, `(int) (host_client->lockedtill - realtime)`.
  - One whose message four back, `tmp = host_client->whensaidhead - fp_messages + 1; if (tmp < 0)
    tmp = 10+tmp;`, was said less than `fp_persecond`, 4, seconds ago is locked for
    `fp_secondsdead`, 10. It is told `"FloodProt: You can't talk for %d seconds.\n"`.
  - Else its time goes in `whensaid`, ten entries round.

  The text goes at `PRINT_CHAT` to each spawned client, but from a spectator with `sv_spectalk` 0
  only to spectators. To a team it goes from a spectator to the spectators, else to the players
  whose userinfo `team` is the speaker's cut to 31 bytes, `if (strcmp(t1, t2) || client->spectator)
  continue;`. Each `Info_ValueForKey` moves its buffers on (QW-9.2).
- **QW-13.12** `download`, `SV_BeginDownload_f`, refuses any of these:
  - a name with `..`;
  - any name with `allow_download` 0;
  - a name starting `.` or `/`;
  - one of `strncmp(name, "skins/", 6)`, `"progs/"` or `"sound/"` with its `allow_download_skins`,
    `_models` or `_sounds` 0;
  - one of `strncmp(name, "maps/", 6)` with `allow_download_maps` 0, which reaches the string's NUL
    and so refuses only the name `maps/`;
  - a name without `/`.

  The answer is `svc_download` with `-1` and 0, 4 bytes, the file being sent kept open. Else that
  file is closed, the name lowercased after the checks, and the file opened,
  `host_client->downloadsize = COM_FOpenFile (name, &host_client->download);`; one missing, or a
  map, `strncmp(name, "maps/", 5) == 0`, found in a pack, `file_from_pak`, is refused the same; else
  `SV_NextDownload_f`. `nextdl`, `SV_NextDownload_f`, for a client being sent a file: `r` the rest
  of it up to 768 bytes, `ClientReliableWrite_Begin (host_client, svc_download, 6+r);`, a short of
  `r`, the percent byte and the `r` bytes; the file is closed once `downloadcount` reaches
  `downloadsize`. The pack files are what the host gives, `LoadOptions::packed_files`.
- **QW-13.13** `ptrack`, `SV_PTrack_f`, is only for a spectator:
  - With other than one word after it, it sets `spec_track = 0` and the spectator's `goalentity` to
    the world.
  - `i = atoi(Cmd_Argv(1))` may be below 0, from `MAX_CLIENTS`, 32, on, or a client not spawned or a
    spectator. It then prints `"Invalid client to track\n"` and does the same.
  - Else it sets `spec_track = i + 1` and its `goalentity` to client `i`'s edict.

  A spectator tracking a client is sent that client's `svc_playerinfo` whatever its PVS,
  `!(client->spec_track && client->spec_track - 1 == j)`, with its weapon frame when not 0, `pflags
  |= PF_WEAPONFRAME;` after a spectator's flags are cut to its velocity, and that client's stats,
  `ent = svs.clients[client->spec_track - 1].edict;` (QW-13.6, QW-13.7).
- **QW-13.14** Each client's 64 frames, indexed by sequence `& UPDATE_MASK`, keep the packet
  entities its packet carried, `pack = &frame->entities;`, each `entity_state_t`'s number, origin,
  angles, model, frame, colormap, skin and effects. With no frame asked for, `SV_EmitPacketEntities`
  writes `svc_packetentities` and each entity from its baseline, forced. With one it writes
  `svc_deltapacketentities` and the frame's byte, then the two lists in number order:
  - an entity in both as a delta from the frame's, not forced;
  - one only in the new list from its baseline, forced;
  - one only in the frame's as its number `| U_REMOVE`.

  Then comes a short 0. `SV_WriteDelta (from, to, msg, force)` sets a bit for each of these:
  - each origin axis more than 0.1 away;
  - each angle that differs exactly;
  - each of the model, frame, colormap, skin and effects that differs;
  - `U_MOREBITS` when any of the low nine bits is set, `if (bits & 511)`.

  It writes nothing when none is set and the write is not forced. Else it writes:
  - the short `to->number | (bits&~511)`, and the low byte when `U_MOREBITS` is set;
  - the model, frame, colormap, skin and effects bytes the bits name;
  - for each axis its coordinate and its angle.

  `svc_playerinfo` is, in order:
  - the slot, a short of flags, three coordinates and the frame;
  - `msec`, at most 255, the last command from `nullcmd`, each velocity axis's short, and the model,
    skin, effects and weapon frame bytes the flags name.

  Its flags also mark a player dead, `if (ent->v.health <= 0) pflags |= PF_DEAD;`, and gibbed, `if
  (ent->v.mins[2] != -24) pflags |= PF_GIB;`, which add no bytes. Each nail is six bytes,
  `(int)(ent->v.origin[0]+4096)>>1`, and the same of y and z, each in twelve bits, the pitch in sixteenths
  of a turn in four and the yaw in 256ths in eight.
- **QW-13.15** `SV_FullClientUpdate` writes `svc_updatefrags`, the slot and `old_frags`;
  `svc_updateping` and `SV_CalcPing`; `svc_updatepl` and `lossage`; `svc_updateentertime` and
  `realtime - client->connection_started` as a float; and `svc_updateuserinfo`, the slot, the
  `userid` as a long and the userinfo without its keys starting `_`. `userid` is
  `SVC_DirectConnect`'s `static int userid;`, counted up once a connect passes the password
  checks, `userid++; // so every client gets a unique id`, and kept across levels.
  `connection_started` is set by `new`, `host_client->connection_started = realtime;`, and by a
  drop.
- **QW-13.16** The server's own buffers hold the bytes written to them: a `Write*` to
  `MSG_BROADCAST`, `MSG_ALL`, `MSG_INIT` or `MSG_MULTICAST` goes to `sv.datagram`,
  `sv.reliable_datagram`, the signon buffer or `sv.multicast`, and to `MSG_ONE` to `msg_entity`'s
  client's reliable message after `ClientReliableCheckBlock`. The signon buffer takes these:
  - each baseline, `svc_spawnbaseline`: the edict's short, its model, frame, colormap and skin, then
    each axis's coordinate and angle. A client slot's has the player's model and its edict as its
    colormap;
  - `ambientsound`'s `svc_spawnstaticsound`: three coordinates, the sound's entry, the volume times
    255 and the attenuation times 64;
  - `makestatic`'s `svc_spawnstatic`: the model's entry, frame, colormap and skin, then each axis's
    coordinate and angle.

  `SV_FlushSignon` starts a new buffer once the one written holds `MAX_MSGLEN - 512` bytes or more.
  A serverinfo setting changed by `Cvar_Set` writes `svc_serverinfo`, the key and the value to
  `sv.reliable_datagram`, `SV_SendServerInfoChange`, and `setinfo` writes `svc_setinfo`, the slot,
  the key and the value the userinfo now holds. `pings` writes `svc_updateping`, the slot and a
  short, and `svc_updatepl`, the slot and a byte: three of the four bytes its
  `ClientReliableWrite_Begin (host_client, svc_updatepl, 4);` asks room for.
- **QW-13.17** `SV_BroadcastPrintf` first prints its text on the server's console, `Sys_Printf
  ("%s", string); // print to the console`: never into a redirect or the log, as a
  `Con_Printf` may be (QW-20.5).

## QW-14 The client

**Source:** `QW/client/cl_parse.c`, `CL_ParseServerMessage`, `CL_ParseServerData`,
`CL_ParseSoundlist`, `CL_ParseModellist`, `Sound_NextDownload`, `Model_NextDownload`,
`CL_ParseStartSoundPacket`, `CL_ProcessUserInfo`, `CL_NewTranslation`, `CL_UpdateUserinfo`,
`CL_SetInfo`, `CL_ServerInfo`, `CL_SetStat`, `CL_MuzzleFlash`; `QW/client/cl_ents.c`,
`CL_ParseDelta`, `FlushEntityPacket`, `CL_ParsePacketEntities`, `CL_ParseProjectiles`,
`CL_LinkProjectiles`, `CL_ParsePlayerinfo`, `CL_LinkPlayers`, `CL_LinkPacketEntities`,
`CL_SetSolidEntities`, `CL_SetUpPlayerPrediction`, `CL_SetSolidPlayers`, `CL_EmitEntities`,
`CL_AddFlagModels`, `CL_NewDlight`; `QW/client/cl_tent.c`, `CL_ParseTEnt`, `CL_AllocExplosion`,
`CL_UpdateExplosions`; `QW/client/cl_pred.c`, `CL_PredictUsercmd`, `CL_PredictMove`;
`QW/client/cl_input.c`, `CL_BaseMove`, `CL_FinishMove`, `MakeChar`, `CL_SendCmd`;
`QW/client/cl_parse.c`, `CL_ParseClientdata`, `CL_CalcNet`; `QW/client/cl_main.c`, `Host_Frame`,
`CL_ReadPackets`, `CL_Changing_f`,
`CL_Reconnect_f`, `CL_FullServerinfo_f`; `QW/client/cmd.c`, `Cmd_ForwardToServer_f`;
`QW/client/skin.c`, `Skin_Skins_f`, `Skin_NextDownload`; `QW/client/view.c`, `V_RenderView`,
`DropPunchAngle`, `V_CalcRefdef`; `QW/client/common.c`, `Info_SetValueForStarKey`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The preview host plays QuakeWorld with a client of id's protocol 28 for each local player, over its
own netchan to the server's slot. This section says:

- what it reads;
- the string commands it answers with;
- where it draws the players and entities of each frame.

The client is `crates/qs-client`'s `Client` read as QuakeWorld's; what it draws and plays is Quake's
client's, the view included, where this section is silent. Its status bar is QuakeWorld's own
(QW-16).

### Behaviour

- **QW-14.1** **Withdrawn** 2026-12-04: it said the client keeps no net graph, so `svc_chokecount`'s bytes are passed
  over, and its connection was the server's model of one; replaced by QW-14.9 and QW-14.11.
- **QW-14.2** `CL_ParseServerData` does these in turn:
  - It clears the client and checks the protocol, `if (protover != PROTOCOL_VERSION && ...)
    Host_EndGame ("Server returned version %i, not %i...")`.
  - It reads the level count, the game directory, the player's slot, `if (cl.playernum & 128) {
    cl.spectator = true; cl.playernum &= ~128; }`, the level's name and the ten movevars.
  - It prints the divider, `\35`, thirty-four `\36` and `\37` between blank lines, then `Con_Printf
    ("%c%s\n", 2, str);`.
  - It asks for `soundlist %i 0` with the level count.

  A sound or model list is a count byte, names to an empty one and the next part's count. A count
  not 0 asks for `soundlist %i %i` or `modellist %i %i` from it. The sound list whole asks for
  `modellist %i 0`. The model list whole does these:
  - It loads each model, the world's first, then the client's own (QW-14.6).
  - It sends for `progs/player.mdl` and `progs/eyes.mdl` the CRC of the file, `sprintf(st, "setinfo
    %s %d", !strcmp(loadmodel->name, "progs/player.mdl") ? pmodel_name : emodel_name, (int)crc);`
    (`Mod_LoadAliasModel`), which `SV_Begin_f` checks.
  - It asks for `prespawn %i 0 %i` with the level count and the world's `checksum2`.

  The server's stuffed text runs as the client's command buffer runs it, line by line. The client
  runs these itself, and every other line is the host's, as Quake's stuffed text is:
  - `cmd` sends the rest of its line to the server, `Cmd_ForwardToServer_f`, and nothing with no
    argument.
  - `fullserverinfo` with one argument makes it the serverinfo, and otherwise prints `usage:
    fullserverinfo <complete info string>`.
  - `changing` ends the intermission and waits for the next serverdata, `cls.state = ca_connected;`,
    printing `\nChanging map...\n`.
  - `reconnect` while waiting asks for `new` again, printing `reconnecting...\n`.
  - `bf` flashes the bonus.
- **QW-14.3** **Withdrawn** 2026-12-04: it said the client sends no `clc_delta`, so a `svc_deltapacketentities` is
  illegible, and draws each player where its packet put it, with no prediction; replaced by
  QW-14.12 and QW-14.16.
- **QW-14.4** `CL_SetStat` ends the connection for a stat past `MAX_CL_STATS`, and times each item
  bit `STAT_ITEMS` gains for its flash. `CL_ProcessUserInfo` takes the player's name and colours
  from its userinfo, `atoi(Info_ValueForKey (player->userinfo, "topcolor"))`, and
  `CL_NewTranslation` takes a colour outside 0 to 13 as 13, `if (top > 13 || top < 0) top = 13;`,
  the bottom the same; a slot past `MAX_CLIENTS` ends the connection. `svc_setinfo` and
  `svc_serverinfo` reach the client's build of `Info_SetValueForStarKey`, `#ifndef SERVERONLY`,
  through `Info_SetValueForKey`, which refuses a key that starts with `*`, `Con_Printf ("Can't set *
  keys\n");`. That build:
  - keeps every byte of a `name`, `// client only allows highbits on name`;
  - masks any other key's pair to seven bits and drops a byte below 32;
  - lowers a `team`'s, `// auto lowercase team`.

  `CL_MuzzleFlash` lights 18 units ahead of the player's view, a radius of 200 and `rand()&31`, for
  a tenth of a second.
- **QW-14.5** **Withdrawn** 2026-12-04: it gave only `skins`' request to begin; the client now
  checks, downloads and reads each player's skin first; replaced by QW-25.4.
- **QW-14.6** `CL_ParseTEnt` differs from Quake's in these:
  - Gunshot and blood carry a count byte before the position, `R_RunParticleEffect (pos,
    vec3_origin, 0, 20*cnt);` and 73.
  - Lightning blood is its own, `R_RunParticleEffect (pos, vec3_origin, 225, 50);`.
  - An explosion is Quake's with its sprite, `ex->model = Mod_ForName ("progs/s_explod.spr",
    true);`, drawn at frame `f = 10*(cl.time - ex->start);` until `f >= ex->model->numframes`. It is
    in the free slot or the one started first.

  The rest are Quake's. The client loads `progs/bolt.mdl` to `progs/bolt3.mdl` and the sprite
  itself, after the server's models.
- **QW-14.7** **Withdrawn** 2026-12-04: it said the client predicts no move, as with `cl_nopred 1`; replaced by
  QW-14.14.
- **QW-14.8** Not id's: the preview host loads a level before its QuakeWorld client has signed on.
  So the client's model list, which `Model_NextDownload` loads as it arrives (QW-14.2), comes over
  the signon's frames after the level's drawing was made with none. The host reads that list's
  models then and gives the renderer them. The list replaces the models, skins and sprite frames
  read before.

- **QW-14.9** A local player connects to its slot as the oracle's client does, with the userinfo
  `\name\<player>\topcolor\0\bottomcolor\0\rate\2500\msg\1\noaim\0`, after `getchallenge`, and asks
  for the level with `new`. From then on its client is id's. Its packets are carried by its own
  netchan (QW-12) to the slot, which reads them as a remote client's, `Netchan_Process`, then
  `SV_ExecuteClientMessage`. A bot the host drives (BOT-1.2) connects the same way with its name and
  colours in the userinfo. Its `pmodel` and `emodel` are the server's own CRCs of the two models
  QW-14.2 names, as it loads no model. It sends every signon command in its first packet:
  `soundlist` and `modellist` from 0, `prespawn` with the map's `checksum2`, `spawn` and `begin`; no
  client reads what it is sent. With no `-listen`, the host's server has QuakeWorld's 8 slots,
  `cvar_t maxclients = {"maxclients","8", false, true};`. The client's frame is `Host_Frame`'s:
  `realtime += time;`, and a frame runs once `realtime - oldrealtime` reaches `1.0/fps`, `fps =
  max(30.0, min(cl_maxfps.value, 72.0));` or with no `cl_maxfps` `fps = max(30.0,
  min(rate.value/80.0, 72.0));`, `fps` a float; its length is `host_frametime = realtime -
  oldrealtime;` at most 0.2. The frame reads each packet the netchan accepts, `CL_ReadPackets`,
  sends its command, `CL_SendCmd` (QW-14.10), predicts, `CL_SetUpPlayerPrediction(false);
  CL_PredictMove (); CL_SetUpPlayerPrediction(true);`, and links the entities, `CL_EmitEntities`
  (QW-14.16). `CL_ParseServerMessage` starts with `CL_ParseClientdata` (QW-14.11), reads each
  message of a packet to its end, `default: Host_EndGame ("CL_ParseServerMessage: Illegible server
  message");` for a byte that names none, and a read past the end ends the connection, and ends with
  `CL_SetSolidEntities` (QW-14.13). A QuakeWorld client records no Quake demo.
- **QW-14.10** `CL_SendCmd` keeps each command with its frame, `i = cls.netchan.outgoing_sequence &
  UPDATE_MASK;`, `cl.frames[i].senttime = realtime; cl.frames[i].receivedtime = -1; // we haven't
  gotten a reply yet`. `CL_BaseMove` gives it the view's angles and the input's moves, each a short.
  `CL_FinishMove` returns there for the level's first two, `if (++cl.movemessages <= 2) return;`.
  Otherwise it adds:
  - the buttons;
  - the frame in whole milliseconds, `ms = host_frametime * 1000; if (ms > 250) ms = 100; // time
    was unreasonable`;
  - the impulse once;
  - the moves cut to `MakeChar`'s steps and the angles to 16 bits, `((int)(cmd->angles[i]*65536.0/
    360)&65535) * (360.0/65536.0)`.

  The packet is `clc_move`, the check byte over the three commands with the sequence, the loss
  `CL_CalcNet` returns, and the commands of the sequence two before, the one before and this one,
  each `MSG_WriteDeltaUsercmd` from the last. `CL_CalcNet` marks each of the last 64 sequences'
  latency, `9999` dropped for no reply, `10000` choked, `9998` an invalid delta, else
  `(frame->receivedtime - frame->senttime)*20`, in a ring of 256, and returns `lost * 100 /
  NET_TIMINGS` for those of the 256 marked dropped. A valid frame too old is forgotten, `if
  (cls.netchan.outgoing_sequence - cl.validsequence >= UPDATE_BACKUP-1) cl.validsequence = 0;`, the
  sequences `int`s; with a valid frame, `cl_nodelta` 0 and the client active, `clc_delta` and
  `cl.validsequence&255` follow and the frame keeps the sequence it asked from, else -1. The string
  commands the client sends, `Cmd_ForwardToServer`, go on the reliable message as `clc_stringcmd`
  and the text, sent with the next packet.
- **QW-14.11** `CL_ParseClientdata` takes the sequence the server acknowledged as the frame the
  players are read into, `cl.parsecount = i;` with `i = cls.netchan.incoming_acknowledged;`. It
  takes that frame's `senttime` as `parsecounttime`, and its reply as read now, `frame->receivedtime
  = realtime;`. The latency, `float latency`, is the reply's time, and counts only from 0 to 1
  second. The kept latency falls to a quicker one, `if (latency < cls.latency) cls.latency =
  latency;`, else drifts up, `cls.latency += 0.001;`. `svc_chokecount` marks that many frames before
  the one acknowledged choked, `cl.frames[ (cls.netchan.incoming_acknowledged-1-j)&UPDATE_MASK
  ].receivedtime = -2;`.
- **QW-14.12** `svc_playerinfo` is the slot, a short of flags, three coordinates and the frame, then
  the bytes its flags name (QW-13.14), the command read as `MSG_ReadDeltaUsercmd` from `nullcmd`; a
  slot past `MAX_CLIENTS` ends the connection. The state goes into the frame of `cl.parsecount`,
  `state->messagenum = cl.parsecount;`, its time `state->state_time = parsecounttime - msec*0.001;`
  with `PF_MSEC` and `parsecounttime` without. `CL_ParsePacketEntities` reads into the frame of the
  packet's own sequence, `newpacket = cls.netchan.incoming_sequence&UPDATE_MASK;`, marking it valid.
  A delta, `svc_deltapacketentities`, reads a byte and deltas from the frame that sequence's command
  asked from, `oldpacket = cl.frames[newpacket].delta_sequence;`. One of -1, as `svc_packetentities`
  always, is a full update from nothing. An old frame 63 or more sequences behind is flushed, `if
  (cls.netchan.outgoing_sequence - oldpacket >= UPDATE_BACKUP-1) { FlushEntityPacket (); return; }`;
  otherwise the frame becomes `cl.validsequence`. Each entity number to a short 0 is merged with the
  old frame's, in number order:
  - An old entity before it is copied over unchanged, which in a full update flushes the packet,
    `WARNING: oldcopy on full update`.
  - A new one is read from its baseline. A removal of one not in the old frame in a full update
    flushes the packet, `WARNING: U_REMOVE on full update`, with `cl.validsequence = 0;`.
  - The same number is a delta from the old entity, which in a full update only forgets the valid
    frame, `WARNING: delta on full update`. Or it is a removal that drops it.
  - The old entities left are copied over at the end.

  `FlushEntityPacket` marks the frame invalid, forgets the valid frame and reads the entities to the
  short 0. More than `MAX_PACKET_ENTITIES` ends the connection. A nail is six bytes, `pr->origin[0]
  = ( ( bits[0] + ((bits[1]&15)<<8) ) <<1) - 4096;` and the same for the others, `pr->angles[0] =
  360*(bits[4]>>4)/16; pr->angles[1] = 360*bits[5]/256;`, drawn on `progs/spike.mdl` until the next
  packet; past `MAX_PROJECTILES` the rest are read and dropped.
- **QW-14.13** `CL_SetSolidEntities` makes the world physent 0, at the origin, and adds each
  packet entity of the frame of `cl.parsecount` whose model is loaded and has a hull 1, `if (
  cl.model_precache[state->modelindex]->hulls[1].firstclipnode || ...clipbox )`, at its origin;
  no model sets `clipbox`.
- **QW-14.14** `CL_PredictMove` sets the client's clock, `cl.time = realtime - cls.latency -
  cl_pushlatency.value*0.001; if (cl.time > realtime) cl.time = realtime;` with `pushlatency` -999
  and a positive one set to 0, then does nothing paused, in an intermission, with no valid frame, or
  `if (cls.netchan.outgoing_sequence - cls.netchan.incoming_sequence >= UPDATE_BACKUP-1)`. Else the
  frame of the packet read last, `from = &cl.frames[cls.netchan.incoming_sequence & UPDATE_MASK];`,
  makes the first frame after the signon the client's first active one, `// first update is the
  final signon stage`; under `cl_nopred` the view is that frame's own player, its origin and
  velocity. Otherwise, with the other players solid (QW-14.15), the own player is moved from it
  through each later command, `CL_PredictUsercmd`, each kept as its frame's state. It stops after
  the first sent at or after `cl.time`, `if (to->senttime >= cl.time) break;`. None, or 63, leaves
  the view. The view's origin and velocity are those of the last two moved `f = (cl.time -
  from->senttime) / (to->senttime - from->senttime)` of the way, 0 to 1, and 0 for the same
  `senttime`. A move of more than 128 units on an axis is a teleport, the view the last.
  `CL_PredictUsercmd` runs a command of more than 50 milliseconds as two halves, `if (u->msec >
  50)`. Otherwise it runs the player move (QW-10) from the state's origin, velocity, `oldbuttons`
  and `waterjumptime`, with the command's angles, and `pmove.dead` from the client's health. The
  moved state keeps the weapon frame. `CL_NudgePosition` is never called. The view is the own
  player's of the packet read last, `view_message`, with its velocity and weapon frame, 22 units up,
  -16 dead and 8 gibbed, `V_CalcRefdef`, at the predicted origin. `V_RenderView` runs
  `DropPunchAngle` before `V_CalcRefdef` reads the punch, `cl.punchangle -= 10*host_frametime; if
  (cl.punchangle < 0) cl.punchangle = 0;`, so a kick, -2 or -4, is dropped to 0 before it is drawn.
- **QW-14.15** `CL_SetUpPlayerPrediction (dopred)` places each player of the frame of
  `cl.parsecount` that is in it and has a model:
  - The own player is where its last command left it,
    `cl.frames[cls.netchan.outgoing_sequence&UPDATE_MASK].playerstate[cl.playernum].origin`.
  - Each other is at its origin.
  - With `dopred` and `cl_predict_players` or `cl_predict_players2` each other is moved for half the
    time since its move. That is `msec = 500*(playertime - state->state_time);` with `playertime =
    realtime - cls.latency + 0.02;` no later than `realtime`, at most 255 and nothing at 0 or less.
    The command keeps it, `state->command.msec = msec;`.

  `CL_SetSolidPlayers (playernum)` adds under `cl_solid_players` a box of the player hull's size at
  each placed player but `playernum` and the dead, `if (pplayer->flags & PF_DEAD) continue;`.
- **QW-14.16** `CL_EmitEntities` does nothing for a client not active or with no valid frame, and
  otherwise starts the drawn list empty, `cl_numvisedicts = 0;`, then links the players, the packet
  entities, the nails and the temporary entities. `CL_LinkPlayers` lights each player of the frame
  of `cl.parsecount` in it by its effects: red and blue together, blue, red, bright 16 units up and
  twice as wide, then dim, `CL_NewDlight (j, ..., 200 + (rand()&31), 0.1, ...)`. The client's own is
  never drawn, `// the player object never gets added`, and the view stands for it. Each other with
  a model is drawn so:
  - It has its skin and frame in its own colours.
  - Its angles are `ent->angles[PITCH] = -state->viewangles[PITCH]/3;`, the yaw its view's, the roll
    `V_CalcRoll`'s times 4.
  - It is at its origin or moved half the time since its move as QW-14.15 says against the other
    players.
  - It has a flag on `progs/flag.mdl` behind it for `EF_FLAG1` or `EF_FLAG2`, `CL_AddFlagModels`,
    set back by its frame.

  `CL_LinkPacketEntities` lights each entity of the frame of the packet read last the same way and
  draws each with a model where it is, `f = 0; // FIXME: no interpolation right now`:
  - It is in a player's colours only on `progs/player.mdl`, `if (s1->colormap && (s1->colormap <
    MAX_CLIENTS) && !strcmp(ent->model->name,"progs/player.mdl") )`.
  - A model that rotates does so at `autorotate = anglemod(100*cl.time);` with no pitch or roll.
  - A model with a trail leaves it from where the last frame drew the entity. There is none when it
    was not drawn, and none when it moved more than 128 units on an axis, `abs()` of the difference
    as an `int`. The trails are rocket, grenade, gib, zombie gib, tracer, tracer 2 and tracer 3 in
    that order, a rocket with `dl->radius = 200; dl->die = cl.time + 0.1;`.
- **QW-14.17** `CL_UpdateBeams` starts a beam of the client's own player at the predicted
  origin, not its entity's: "`if (b->entity == cl.playernum+1) // entity 0 is the world`",
  "`VectorCopy (cl.simorg, b->start);`" (`QW/client/cl_tent.c`). The rest is CLIENT-6.4.

## QW-15 The game directory, the info commands and stuffed text

**Source:** `QW/client/common.c`, `COM_InitFilesystem`, `COM_AddGameDirectory`, `COM_Gamedir`;
`QW/server/sv_ccmds.c`, `SV_SetPlayer`, `SV_SendServerInfoChange`, `SV_Serverinfo_f`,
`SV_Localinfo_f`, `SV_User_f`, `SV_Gamedir`, `SV_Gamedir_f`, `SV_InitOperatorCommands`;
`QW/client/cvar.c`, `Cvar_Set`, `Cvar_Command`; `QW/client/cmd.c`, `Cmd_ExecuteString`,
`Cmd_Exec_f`, `cl_warncmd`; `QW/client/common.c`, `COM_Parse`; `QW/client/cl_main.c`, `Host_Init`; `QW/client/cl_main.c`, `CL_Color_f`, the
settings registered with `info` set; `QW/client/cl_parse.c`, `CL_ParseServerMessage`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

QuakeWorld's server keeps its own search path, which the operator's `gamedir` command chooses,
and its own console commands for the info strings. Team Fortress 2.9 reads `*gamedir` at
worldspawn and stuffs commands into its clients that they must run, so the preview host runs
these as id's server and client do.

### Behaviour

- **QW-15.1** `COM_InitFilesystem` takes the base directory from `-basedir`, `if (i && i <
  com_argc-1) strcpy (com_basedir, com_argv[i+1]);`, else the host's, and adds two directories
  under it, `COM_AddGameDirectory (va("%s/id1", com_basedir) ); COM_AddGameDirectory
  (va("%s/qw", com_basedir) );`, each with its `pak0.pak`, `pak1.pak` and on to the first
  missing, a later one searched first; `-game` is not read. The server's `COM_CheckRegistered`
  is Quake's, with no refusal of the shareware data, which only the client has.
- **QW-15.2** `COM_Gamedir (dir)` takes a name one of these ways:
  - It refuses a name with `..`, `/`, `\` or `:` in it, `Con_Printf ("Gamedir should be a single
    filename, not a path\n");`.
  - It does nothing for the name it last took, `if (!strcmp(gamedirfile, dir)) return; // still the
    same`, that name `qw` after `COM_AddGameDirectory`.
  - Else it takes the name and frees the search path back to `id1` and `qw`. For `id1` or `qw` it
    stops there, `if (!strcmp(dir,"id1") || !strcmp(dir, "qw")) return;`, leaving `com_gamedir` as
    it was. For any other name it sets `sprintf (com_gamedir, "%s/%s", com_basedir, dir);` and adds
    that directory and its packs after `id1` and `qw`.

  Not id's: the preview host reads a level's files through a search path it builds as the level
  loads, so the directory `COM_Gamedir` added stays the server's until the next level, which is
  loaded through `id1`, `qw` and it.
- **QW-15.3** `gamedir` alone prints `Con_Printf ("Current gamedir: %s\n", com_gamedir);`; with
  more than one argument `Con_Printf ("Usage: gamedir <newdir>\n");`; with a name that is not a
  single file name `Con_Printf ("Gamedir should be a single filename, not a path\n");`; else
  `COM_Gamedir (dir); Info_SetValueForStarKey (svs.info, "*gamedir", dir,
  MAX_SERVERINFO_STRING);`. The base directory is `-basedir`'s, else the directory the host was
  started in.
- **QW-15.4** `sv_gamedir` alone prints `Con_Printf ("Current *gamedir: %s\n", Info_ValueForKey
  (svs.info, "*gamedir"));`; with more than one argument `Con_Printf ("Usage: sv_gamedir
  <newgamedir>\n");`; with a name that is not a single file name `Con_Printf ("*Gamedir should
  be a single filename, not a path\n");`; else sets `*gamedir` alone and leaves the search path
  as it is.
- **QW-15.5** `serverinfo` alone prints `Server info settings:` and the serverinfo as
  `Info_Print` prints it (QW-13.2); with other than two arguments `Con_Printf ("usage:
  serverinfo [ <key> <value> ]\n");`; a key starting with `*` `Con_Printf ("Star variables
  cannot be changed.\n");`; else `Info_SetValueForKey (svs.info, Cmd_Argv(1), Cmd_Argv(2),
  MAX_SERVERINFO_STRING);`, then "if this is a cvar, change it too", its string replaced with
  no other effect, then `SV_SendServerInfoChange`. That, and the server's `Cvar_Set` of a
  setting with `info` set, `Info_SetValueForKey (svs.info, var_name, value,
  MAX_SERVERINFO_STRING); SV_SendServerInfoChange(var_name, value);`, write `svc_serverinfo`,
  the key and the value to the reliable datagram once a level runs, `if (!sv.state) return;`.
- **QW-15.6** `localinfo` is `serverinfo` on the localinfo, `Local info settings:` and `usage:
  localinfo [ <key> <value> ]`, limited to `MAX_LOCALINFO_STRING`, with no setting changed and
  nothing sent.
- **QW-15.7** `user` with other than one argument prints `Con_Printf ("Usage: info
  <userid>\n");`; else `SV_SetPlayer` finds the client in use, `if (!cl->state) continue;`,
  whose `userid` is `atoi` of it, and its userinfo is printed as `Info_Print` prints it; with
  none, `Con_Printf ("Userid %i is not on the server\n", idnum);`. Each of `serverinfo`,
  `localinfo`, `user`, `gamedir` and `sv_gamedir` is the server's command, run before Quake's
  console commands of the same name, on the host's console only. A client's console, which
  runs what the server stuffs into it (QW-15.10), has none of them: it forwards `serverinfo` to
  the server, `Cmd_AddCommand ("serverinfo", NULL);`, which prints the serverinfo to it, and
  the others are unknown to it.
- **QW-15.8** Not id's: the preview host started with `-game <dir>` under the QuakeWorld definition
  runs `gamedir "<dir>"` before the first level loads, as a QuakeWorld server is started with
  `+gamedir`. It runs it ahead of its startup text, whose `wait` would hold it past the level's
  spawn. So a mod that reads `*gamedir` sees its own directory and its files are found. The startup
  text may leave a game directory other than the one the first level was read through, as a
  `gamedir` in a configuration with no `-game` does. That level is then read again through it, its
  host kept, as qwsv runs a `+gamedir` before its `+map`.
- **QW-15.9** A local player's console runs QuakeWorld's client settings with `info` set, as
  `Cvar_Command` runs them. They are `password`, `spectator`, `name`, `team`, `skin`, `topcolor`,
  `bottomcolor`, `rate`, `noaim` and `msg`:
  - Alone it prints `Con_Printf ("\"%s\" is \"%s\"\n", v->name, v->string);`, its value the player's
    userinfo's.
  - With an argument it is `Cvar_Set`, which a connected client sends as `SZ_Print
    (&cls.netchan.message, va("setinfo \"%s\" \"%s\"\n", var_name, value));` (QW-9.5).

  The client's own userinfo is set first, `Info_SetValueForKey (cls.userinfo, var_name, value,
  MAX_INFO_STRING);`, connected or not, and a setting alone prints its value there; a local player
  joins with it, so what its console set before it was in use reaches the server. Not id's, as the
  host's console is also qwsv's: there a name the server registers too, `password`, is the server's
  setting. `color` is `CL_Color_f`: alone it prints `"color" is "<top> <bottom>"` from the userinfo
  and `color <0-13> [0-13]`; with one argument both colours are its `atoi`, with two each its own,
  each `&= 15` and held to 13, `if (top > 13) top = 13;`, then `Cvar_Set ("topcolor", num)` and
  `Cvar_Set ("bottomcolor", num)`. A local player not in use sends nothing.
- **QW-15.10** `svc_stufftext` adds its string to the client's command buffer, `Cbuf_AddText
  (s);`, which runs after the packet is read, so the strings of one packet run as one text and
  a command stuffed in pieces, `stuffcmd (self, "color "); stuffcmd (self, st); stuffcmd (self,
  "\n");`, runs whole. Each line the client does not run itself (QW-14.2) goes to the local
  player's own console, a client's and not the host's, the first player's included, and runs
  at the start of the next frame. A packet's text stuffed before an `svc_disconnect` still
  runs, as `Host_EndGame` leaves the buffer `Cbuf_AddText` filled. Not id's, as a local client is not: what a bot the host drives is stuffed runs in its
  console (BOT-1.8).
- **QW-15.11** QuakeWorld's client registers `cl_warncmd`, "`cvar_t cl_warncmd =
  {"cl_warncmd", "0"};`" (`QW/client/cmd.c`), and `Host_Init` adds "`Cbuf_AddText
  ("cl_warncmd 1\n");`" after "`Cbuf_InsertText ("exec quake.rc\n");`", so it is 1 once the
  startup text has run. `Cmd_ExecuteString` prints a word that is no command, alias nor
  setting only "`if (!Cvar_Command () && (cl_warncmd.value || developer.value))`", `Con_Printf
  ("Unknown command \"%s\"\n", Cmd_Argv(0));`, and `Cmd_Exec_f` prints "`execing %s`" under
  the same test; "`couldn't exec %s`" is printed whatever it is. Team Fortress stuffs
  `is_aliased` into a client that joins (`TeamFortress_MOTD`: "`if (self.motd == 4)
  stuffcmd(self,"is_aliased\n");`") before it stuffs the alias, so a client joining for the
  first time prints `Unknown command "is_aliased"`, as id's does. Quake's console prints both
  always (PHYS-13.3).
- **QW-15.12** QuakeWorld's `COM_Parse` (`QW/client/common.c`, which the server builds too)
  skips white space and `//` comments and reads a quoted string as Quake's does, but has no
  single-character tokens: a word runs "`while (c>32);`", so `{ } ( ) ' :` are part of it.
  `Cmd_TokenizeString` splits every console line, stuffed text, client command and
  out-of-band packet with it, and `ED_LoadFromFile` the entity lump; an address such as
  `127.0.0.1:27500` is one word.
- **QW-15.13** Not id's, which reads no `-game` (QW-15.1) and has one game directory at a time
  (QW-15.2): the preview host may be given several, as a project with a `base` is (PRJ-2.14). It
  adds every one but the last after `id1` and `qw`, in order, each with its packs. The last is the
  one `gamedir` is run with (QW-15.8). So a mod's files are searched first, then those of the folder
  it is built on, then `qw`'s. They stay when `gamedir` changes the game directory.

## QW-16 The status bar and the scoreboards

**Source:** `QW/client/sbar.c`, `Sbar_Init`, `Sbar_ShowTeamScores`, `Sbar_DontShowTeamScores`,
`Sbar_DrawPic`, `Sbar_DrawSubPic`, `Sbar_DrawCharacter`, `Sbar_DrawString`, `Sbar_DrawNum`,
`Sbar_SortFrags`, `Sbar_SortTeams`, `Sbar_ColorForMap`, `Sbar_SoloScoreboard`,
`Sbar_DrawInventory`, `Sbar_DrawFrags`, `Sbar_DrawFace`, `Sbar_DrawNormal`, `Sbar_Draw`,
`Sbar_TeamOverlay`, `Sbar_DeathmatchOverlay`, `Sbar_MiniDeathmatchOverlay`,
`Sbar_IntermissionOverlay`, `Sbar_FinaleOverlay`; `QW/client/gl_screen.c`, `SCR_CalcRefdef`,
`SCR_UpdateScreen`; `QW/client/gl_draw.c`, `Draw_SubPic`, `Draw_Alt_String`;
`QW/client/cl_main.c`, `cl_sbar`, `cl_hudswap`; `QW/client/cl_parse.c`,
`CL_ProcessUserInfo`, `CL_ParseServerMessage` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

QuakeWorld's client draws its own status bar, not Quake's. It is on the 2D layer's own coordinates
from its left edge, over a view that fills the screen by default. It has:

- each player's ping, packet loss and time in the game;
- the team scores Team Fortress players read;
- a small scoreboard beside the bar on a wide screen.

`vid.width` and `vid.height` below are the 2D layer's, `sb_lines` the view size's rows of the bar
(VIEW-6.4).

### Behaviour

- **QW-16.1** `cl_sbar` and `cl_hudswap` are registered "`{"cl_sbar", "0", true}`" and
  "`{"cl_hudswap", "0", true}`", archived. `Sbar_Draw` takes "`headsup = !(cl_sbar.value ||
  scr_viewsize.value<100);`" and returns with nothing drawn "`if (scr_con_current == vid.height)`".
  Its pieces are drawn where `Sbar_DrawPic` puts them, "`Draw_Pic (x /* + ((vid.width - 320)>>1) */,
  y + (vid.height-SBAR_HEIGHT), pic);`", from the layer's left whatever its width, in this order:
  - With `sb_lines > 24` it draws the inventory (QW-16.3) "`if (!cl.spectator || autocam ==
    CAM_TRACK)`" and the frag list (QW-16.5) "`if (!headsup || vid.width<512)`".
  - With `sb_lines > 0` it draws the main area (QW-16.2, QW-16.4).
  - For a dead player it draws the team overlay (QW-16.8) "`if (atoi(Info_ValueForKey(cl.serverinfo,
    "teamplay")) > 0 && !sb_showscores)`", else the deathmatch overlay (QW-16.6).
  - For any other player it draws the deathmatch overlay with `+showscores` held, or else the team
    overlay with `+showteamscores`.
  - It tiles beside the bar, "`if (vid.width > 320 && !headsup) Draw_TileClear (320, vid.height -
    sb_lines, vid.width - 320, sb_lines);`".
  - With `sb_lines > 0` it draws the small scoreboard (QW-16.9).

  `SCR_CalcRefdef` leaves the bar its rows only "`if (cl_sbar.value || !full)`": with `cl_sbar 0`
  and a view size of 100 or more the view is the whole layer, "`h = vid.height`", and the bar is
  drawn over it.
- **QW-16.2** `Sbar_DrawNormal` draws the `sbar` picture "`if (cl_sbar.value ||
  scr_viewsize.value<100)`", then the armour, the face, the health and the ammo as Quake's
  (HUD-1.2, HUD-1.3), the items read from `cl.stats[STAT_ITEMS]`, with none of the mission
  packs' pictures. The face is drawn only above 0 health, so `cl.stats[STAT_HEALTH] / 20` is 0
  to 4.
- **QW-16.3** `Sbar_DrawInventory` draws the `ibar` picture only when not heads-up. A weapon's flash
  is Quake's (HUD-1.4) but "`if (flashon < 0) flashon = 0;`". Heads-up, each weapon is
  "`Sbar_DrawSubPic ((hudswap) ? 0 : (vid.width-24),-68-(7-i)*16 ,
  sb_weapons[flashon][i],0,0,24,16);`", the shotgun only "`if (i || vid.height>200)`". Each ammo
  count is the part of `ibar` "`3+(i*48), 0, 42, 11`" at "`(hudswap) ? 0 : (vid.width-42), -24 -
  (4-i)*11`". Its three digits are at 3, 11 and 19 from the left or `vid.width` less 39, 31 and 23,
  through `Sbar_DrawCharacter`'s 4 to the right. `Draw_SubPic` draws the part `srcx, srcy, width,
  height` of the picture `width` by `height`. Solid, the weapons and counts are Quake's. "`hudswap =
  cl_hudswap.value;`" stores the float in a `qboolean`, so a value between -1 and 1 is the right
  edge. The items and the sigils are drawn whatever their time, "`flashon = 0;`".
- **QW-16.4** `Sbar_SoloScoreboard`, for the scores held or 0 health, draws `scorebar` and
  "`sprintf (str,"Time :%3i:%i%i", minutes, tens, units); Sbar_DrawString (184, 4, str);`" of
  `cl.time`, no monsters, secrets or level name. A spectator not tracking anyone sees
  `scorebar`, "`Sbar_DrawString (160-7*8,4, "SPECTATOR MODE");`" and
  "`Sbar_DrawString(160-14*8+4, 12, "Press [ATTACK] for AutoCamera");`"; one tracking a player
  the main area and "`sprintf(st, "Tracking %-.13s, [JUMP] for next",
  cl.players[spec_track].name); Sbar_DrawString(0, -8, st);`".
- **QW-16.5** `Sbar_SortFrags (includespec)` takes the slots with a name and sorts them by frags
  with Quake's bubble sort (HUD-1.5). It takes spectators only with `includespec`, whose frags it
  sets "`cl.players[i].frags = -999;`". A spectator's frags are drawn nowhere and are sent again
  when one rejoins as a player, so they are taken as -999 in the sort alone. `Sbar_ColorForMap`
  holds its row to 0 to 13 and returns "`m *= 16; return m < 128 ? m + 8 : m + 8;`" of the `atoi` of
  `topcolor` and `bottomcolor`. `Sbar_DrawFrags` draws up to four players as Quake's (HUD-1.5) at
  `Draw_Fill (x*8 + 10, y, 28, 4, top)` with "`y = vid.height - SBAR_HEIGHT - 23`", the frags the
  first three characters of `%3i`. `CL_ProcessUserInfo` keeps "`strncpy (player->name, ...,
  sizeof(player->name)-1);`" of `MAX_SCOREBOARDNAME` 16, a name's first 15 characters.
- **QW-16.6** `Sbar_DeathmatchOverlay (start)` draws, unless `start`, "`Draw_Pic
  (160-pic->width/2, 0, pic);`" of `gfx/ranking.lmp`. From `y` `start` or 24 it draws the header, a
  rule of characters 29 to 31 below it. The header is "`ping pl time frags team name`" at x 4 with
  `teamplay` or "`ping pl time frags name`" at x 16. Then it draws each player of `Sbar_SortFrags
  (true)` "`while y <= vid.height-10`":
  - The ping is held to 0 to 999 as `%4i`.
  - The loss is `%3i` at x + 32, in the high characters above 25, "`Draw_Character (x, y, (*str) |
    0x80)`".
  - A spectator has "`(spectator)`" at x + 40 and the name.

  Anyone else has:
  - the minutes "`minutes = (int)total/60;`" as `%4i` at x + 64. The total is "`total =
    cl.completed_time - s->entertime`" in an intermission and "`realtime - s->entertime`" out of
    one, each stored in an int;
  - the colours 40 wide at x + 104, and the frags' three characters at x + 112;
  - characters 16 and 17 at x + 104 and x + 136 around the viewer's own;
  - with `teamplay` the team's first four characters at `x + 152`;
  - the name at `x + 152`, or `x + 192` with `teamplay`.
- **QW-16.7** The overlay asks for everyone's ping "`if (realtime - cl.last_ping_request >
  2)`", `clc_stringcmd` `pings` on the reliable message, `cl.last_ping_request` cleared with
  `cl`. Its rows are 10 apart, the shirt's colour 4 high at y; "`if (y >= vid.height-10) //
  we ran over the screen size, squish largegame = true;`", a static nothing sets back, after
  which they are 8 apart and the shirt's colour "`Draw_Fill ( x+104, y+1, 40, 3, top)`".
- **QW-16.8** `+showteamscores` and `-showteamscores` set and clear `sb_showteamscores`;
  `+showscores` and `-showscores` are Quake's (HUD-1.1). `Sbar_SortTeams` gives no teams "`if
  (!teamplay)`". Else it makes each team of a player with a name and not a spectator, by
  "`strncpy(t, Info_ValueForKey(s->userinfo, "team"), 16)`" and none for an empty team. It adds the
  frags, the players and the pings' least, most and sum, the least starting at 999. It orders them
  by frags, each place swapped with any later team of more. `Sbar_TeamOverlay` is the deathmatch
  overlay without `teamplay`; else the title, "`low/avg/high team total players`" at (36, 24), its
  rule, and each team "`while y <= vid.height-10`":
  - "`%3i/%3i/%3i`" of the least, the average `ptotal / players` and the most, each held to 0 to
    999;
  - the team's first four characters at x + 104;
  - the frags `%5i` at x + 144 and the players `%5i` at x + 192;
  - characters 16 and 17 at x + 96 and x + 136 around the viewer's team by "`strncmp(..., tm->team,
    16)`".

  Then comes the deathmatch overlay from 8 below.
- **QW-16.9** `Sbar_MiniDeathmatchOverlay` draws nothing "`if (vid.width < 512 || !sb_lines)`", with
  no players, or with fewer than three rows, "`numlines = sb_lines/8`". From "`y = vid.height -
  sb_lines - 1`" at x 324 it lists the players of `Sbar_SortFrags (false)`, "`while y < vid.height -
  8 + 1`". It starts from the viewer's place less half the rows, or from the first when the viewer
  is not among them, held to the list. Each row has:
  - the colours 40 by 3 at y + 1 and 40 by 4 at y + 4;
  - the frags at x + 8, characters 16 and 17 at x and x + 32 around the viewer;
  - with `teamplay` the team's first four characters at x + 48;
  - the name's first 16 at x + 48, or x + 88 with `teamplay`.

  From a width of 640 with `teamplay`, it draws character 14 every 2 rows down x + 208 from
  `vid.height - sb_lines` "`while y < vid.height - 6`". Then from x + 224 it draws each team of
  `Sbar_SortTeams` "`while y <= vid.height`". A team has its first four characters and its frags
  `%5i` at x + 40. The viewer's team is between characters 16 and 17 at x - 8 and x + 32.
- **QW-16.10** `SCR_UpdateScreen` draws "`if (cl.intermission == 1 && key_dest == key_game)
  Sbar_IntermissionOverlay ();`", the team overlay "`if (atoi(Info_ValueForKey(cl.serverinfo,
  "teamplay")) > 0 && !sb_showscores)`" else the deathmatch overlay; "`else if
  (cl.intermission == 2 && key_dest == key_game) { Sbar_FinaleOverlay ();
  SCR_CheckDrawCenterString (); }`", `gfx/finale.lmp` at "`(vid.width-pic->width)/2, 16`";
  else the crosshair, the centre print and `Sbar_Draw`. It has no cutscene's branch.
  `svc_intermission` and `svc_finale` set "`cl.completed_time = realtime;`" in an int.

## QW-17 The net graph

**Source:** `QW/client/gl_ngraph.c`, `R_LineGraph`, `R_NetGraph`; `QW/client/gl_rmain.c`,
`r_netgraph`; `QW/client/gl_rmisc.c`, `R_Init`; `QW/client/gl_screen.c`, `SCR_UpdateScreen`; `QW/client/cl_parse.c`,
`CL_CalcNet`; `QW/client/menu.c`, `M_DrawTextBox`; `QW/client/gl_vidnt.c`, `VID_SetPalette`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

GLQuakeWorld can draw the latency of the last 256 packets as a graph above the status bar,
with the packet loss above it.

### Behaviour

- **QW-17.1** `r_netgraph` is registered "`{"r_netgraph","0"}`", not archived.
  `SCR_UpdateScreen` draws the graph after `SCR_TileClear` and before any of its branches
  (QW-16.10), "`if (r_netgraph.value) R_NetGraph ();`".
- **QW-17.2** `R_NetGraph` takes "`lost = CL_CalcNet();`" (QW-14.10) and draws column
  "`NET_TIMINGS-1-a`" of a texture 256 wide and "`NET_GRAPHHEIGHT`" 32 high from
  "`packet_latency[(cls.netchan.outgoing_sequence-a) & NET_TIMINGSMASK]`", the newest at the right.
  `R_LineGraph` colours a column:
  - "`0x6f; // yellow`" for 10000, a choked packet;
  - "`0x4f; // red`" for 9999, a dropped one;
  - "`0xd0; // blue`" for 9998, an invalid delta;
  - "`0xfe; // white`" for a latency.

  "`if (h>s) h = s;`" holds it to 32 rows. From the bottom each of its `h` rows is "`if (i & 1) ...
  = 0xff; else ... = (byte)color;`", every other row, and the rows above it 0xff. The texels become
  "`d_8to24table[ngraph_texels[y][x]]`", "`d_8to24table[255] &= 0xffffff; // 255 is transparent`",
  linearly filtered.
- **QW-17.3** It is placed at "`y = vid.height - sb_lines - 24 - NET_GRAPHHEIGHT - 1;`":
  "`M_DrawTextBox (x, y, NET_TIMINGS/8, NET_GRAPHHEIGHT/8 + 1);`" with "`x = -((vid.width -
  320)>>1);`", which `M_DrawTransPic` moves back to the layer's left edge, "`sprintf(st, "%3i%%
  packet loss", lost); Draw_String(8, y, st);`" 8 below, and the texture 256 by 32 at x 8, 8
  below that, alpha tested as the 2D layer is.

## QW-18 Remote screenshots

**Source:** `QW/server/sv_ccmds.c`, `SV_Snap`, `SV_Snap_f`, `SV_SnapAll_f`, `SV_InitOperatorCommands`;
`QW/server/sv_user.c`, `SV_NextUpload`, `SV_NoSnap_f`; `QW/server/sv_main.c`, `SV_DropClient`;
`QW/client/gl_screen.c`, `scr_allowsnap`, `SCR_Init`, `SCR_RSShot_f`, `MipColor`,
`SCR_DrawCharToSnap`, `SCR_DrawStringToSnap`, `WritePCXfile`; `QW/client/gl_draw.c`, `Draw_Init`;
`QW/client/cl_parse.c`, `CL_NextUpload`, `CL_StartUpload`, `CL_IsUploading`, `CL_StopUpload`;
`QW/client/cl_main.c`, `CL_Init`, `CL_Disconnect`; `QW/client/cmd.c`, `Cmd_ForwardToServer_f`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The server's operator asks a client for a picture of its screen. The client draws it small, stamps
it with the date, the server and its name, and uploads it as a PCX. The server writes that under its
game directory.

### Behaviour

- **QW-18.1** The client registers "`{"scr_allowsnap", "1"}`", not archived, and the commands
  "`Cmd_AddCommand ("snap",SCR_RSShot_f);`", "`Cmd_AddCommand ("nextul", CL_NextUpload);`" and
  "`Cmd_AddCommand ("stopul", CL_StopUpload);`". GLQuakeWorld's `SCR_RSShot_f` never reads
  `scr_allowsnap`; only the software client's does, so a GL client always answers. Its
  `Cmd_ForwardToServer_f`, `cmd`, after "`Can't \"%s\", not connected\n`" for a disconnected
  client, runs `snap` itself when its first word is `snap` in any case, "`if
  (Q_strcasecmp(Cmd_Argv(1), "snap") == 0) { Cbuf_InsertText ("snap\n"); return; }`", whether
  the server stuffed the `cmd` or the player typed it. The server's operator has `snap` and
  `snapall`, "`Cmd_AddCommand ("snap", SV_Snap_f);`"; a host console that is both runs the
  operator's `snap` first, as QW-15.7 runs the operator's commands, and the client's `snap`
  from `cmd snap`.
- **QW-18.2** `SV_Snap_f`: with other than one word after it, "`Usage:  snap <userid>\n`"; else
  `SV_Snap(atoi(Cmd_Argv(1)))`. `SV_SnapAll_f` runs `SV_Snap` of each client "`if (cl->state <
  cs_connected || cl->spectator) continue;`" passes. `SV_Snap (uid)` finds the first slot in use,
  zombies included, "`if (!cl->state) continue;`", whose `userid` is `uid`, else prints "`userid not
  found\n`". It makes the directories `gamedirfile` and "`%s/snap`", `Sys_mkdir`, which may already
  exist. It takes the first of "`%s/snap/%d-00.pcx`" to "`%d-99.pcx`" for which
  "`Sys_FileTime(checkname) == -1`", no such file. The name has `gamedirfile` (QW-15.2) and the
  `uid`, the two digits "`i/10 + '0'`" and "`i%10 + '0'`", and the path is relative to the working
  directory. When all 100 exist it prints "`Snap: Couldn't create a file, clean some out.\n`" and
  asks nothing. Else the path becomes the client's `uploadfn`, replacing any, the upload's file left
  as it was; `remote_snap` is "`sv_redirected != RD_NONE`"; the client is stuffed "`cmd snap`",
  "`ClientReliableWrite_Begin (cl, svc_stufftext, 24);`"; and the console prints "`Requesting snap
  from user %d...\n`". `uploadfn` is "`char uploadfn[MAX_QPATH];`" and `strcpy` overflows it for a
  path of 64 bytes or more, undefined; the simulation keeps the whole path.
- **QW-18.3** `SV_NextUpload` with an upload asked for reads "`size = MSG_ReadShort (); percent
  = MSG_ReadByte ();`". On the first chunk, "`if (!host_client->upload)`", it creates the file,
  "`fopen(host_client->uploadfn, "wb")`"; when that fails, "`Sys_Printf("Can't create %s\n",
  ...)`", `stopul` stuffed and `uploadfn` cleared, the chunk's bytes left unread; else
  "`Sys_Printf("Receiving %s from %d...\n", host_client->uploadfn, host_client->userid);`"
  and, for a `remote_snap`, the same out of band to the address that asked. The `size` bytes
  are written, "`fwrite (net_message.data + msg_readcount, 1, size, ...)`", those past the
  end of the message not there to write, and "`Con_DPrintf ("UPLOAD: %d received\n",
  size);`". A negative size, which `fwrite` takes as a count past any buffer, undefined, and
  which moves `msg_readcount` back, writes and passes over nothing, as QW-11.6 passes over it. "`if (percent !=
  100)`" stuffs "`nextul\n`", `ClientReliableWrite_Begin (host_client, svc_stufftext, 8)`;
  else the file is closed and "`Sys_Printf("%s upload completed.\n", host_client->uploadfn);`",
  with, for a `remote_snap`, "`%s upload completed.\nTo download, enter:\ndownload %s\n`" out
  of band. `uploadfn` stays set after a completed upload, so a later `clc_upload` opens the
  same file again. `Sys_Printf` goes to the server's console, not to a client's redirect.
- **QW-18.4** `SCR_RSShot_f`: nothing "`if (CL_IsUploading())`" or "`if (cls.state < ca_onserver)`";
  else "`Remote screen shot requested.\n`". It reads the whole frame, "`glReadPixels (glx, gly,
  glwidth, glheight, GL_RGB, GL_UNSIGNED_BYTE, newbuf );`", rows from the bottom. It shrinks it in
  place to "`w = (vid.width < RSSHOT_WIDTH) ? glwidth : RSSHOT_WIDTH;`" by "`h = (vid.height <
  RSSHOT_HEIGHT) ? glheight : RSSHOT_HEIGHT;`", 320 by 200. Pixel `x, y` averages, in ints, the
  frame's from "`dx = x * fracw;`" to "`dex = (x + 1) * fracw;`" and likewise in y, "`if (dex == dx)
  dex++; // at least one`", with "`fracw = (float)glwidth / (float)w;`". It is stored "`*dest++ = r;
  *dest++ = b; *dest++ = g;`", blue before green, over the buffer it is reading. Each pixel then
  becomes "`MipColor(src[0], src[1], src[2])`", the first palette index of the least sum of squared
  differences, so its blue is matched against the palette's green. The date, "`ctime(&now)`" without
  its newline, the server's name, "`cls.servername`", and the client's `name`, each cut at 79 bytes,
  are drawn right-aligned, "`w - strlen(st)*8`", their tops at rows "`h - 1`", "`h - 11`" and "`h -
  21`" of the bottom-up image, the top of the picture: `SCR_DrawCharToSnap` writes each byte of the
  character's 8 by 8 cell of `draw_chars`, whose 0 `Draw_Init` made 255, "`if (data[x]==0) data[x] =
  255;`", going one row of the picture back for each row of the character. The picture then goes to
  `WritePCXfile (pcxname, newbuf, w, h, w, host_basepal, true)`, which uploads it, and "`Wrote
  %s\n`" is printed with `pcxname`, an array never set, undefined; the simulation prints it empty,
  "`Wrote \n`".
- **QW-18.5** `WritePCXfile` writes these in order:
  - a 128-byte header: "`manufacturer = 0x0a; version = 5; encoding = 1; bits_per_pixel = 8;`",
    `xmin` and `ymin` 0, "`xmax = ...(width-1)`", "`ymax = ...(height-1)`", "`hres = ...width`",
    "`vres = ...height`", a zeroed 48-byte palette, "`color_planes = 1`", "`bytes_per_line =
    ...width`", "`palette_type = ...2`" and zeroed filler;
  - the rows from the last of the bottom-up buffer, "`data += rowbytes * (height - 1);`", each byte
    as it is unless "`(*data & 0xc0) == 0xc0`", which is written after "`0xc1`";
  - "`0x0c; // palette ID byte`" and the 768 bytes of `host_basepal`.

  "`if (upload) CL_StartUpload((void *)pcx, length);`".
- **QW-18.6** `CL_StartUpload`: nothing "`if (cls.state < ca_onserver)`"; else an upload in
  progress is replaced, "`Con_DPrintf("Upload starting of %d...\n", size);`", and
  `CL_NextUpload`. `CL_NextUpload`, the `nextul` command, does nothing with no upload; else
  writes on the reliable message `clc_upload`, "`MSG_WriteShort (&cls.netchan.message, r);`"
  for the next at most 768 bytes, "`percent = upload_pos*100/size;`" after them with "`if
  (!size) size = 1;`", and the bytes; "`Con_DPrintf ("UPLOAD: %6d: %d written\n",
  upload_pos - r, r);`"; and once all are written "`Upload completed\n`" and no upload.
  `CL_IsUploading` is "`if (upload_data) return true;`". `CL_StopUpload`, the `stopul` command,
  forgets the upload; `CL_Disconnect` runs it.
- **QW-18.7** The simulation's host is the server and its local clients in one process:
  - The date is the host's local time as `ctime` gives it, "`%a %b %e %H:%M:%S %Y`".
  - A local client's `cls.servername` is `local`, the name Quake's `Host_Map_f` connects to,
    "`CL_EstablishConnection ("local");`".
  - The frame `SCR_RSShot_f` reads is the next one drawn.
  - The operator's commands run on the host's console unredirected, "`sv_redirected`" `RD_NONE`. So
    `remote_snap` is false and the out-of-band prints are never sent.
- **QW-18.8** `SV_NoSnap_f`, a client's `snap` reaching the server, which id's client never
  forwards (QW-18.1): "`if (*host_client->uploadfn) { *host_client->uploadfn = 0;
  SV_BroadcastPrintf (PRINT_HIGH, "%s refused remote screenshot\n", host_client->name); }`",
  the upload's file left open; else nothing. `SV_DropClient` closes the client's `download`
  and `upload` and clears `uploadfn`.

## QW-19 The spectator camera

**Source:** `QW/client/cl_cam.c`, `cl_hightrack`, `cl_chasecam`, `vectoangles`, `vlen`,
`Cam_DrawViewModel`, `Cam_DrawPlayer`, `Cam_Unlock`, `Cam_Lock`, `Cam_DoTrace`, `Cam_TryFlyby`,
`Cam_IsVisible`, `InitFlyby`, `Cam_CheckHighTarget`, `Cam_Track`, `Cam_FinishMove`, `Cam_Reset`,
`CL_InitCam`; `QW/client/cl_input.c`, `CL_SendCmd`, `CL_BaseMove`, `CL_FinishMove`;
`QW/client/cl_main.c`, `CL_Disconnect`; `QW/client/cl_ents.c`, `CL_LinkPlayers`;
`QW/client/gl_rmain.c`, `R_DrawViewModel`; `QW/client/cl_parse.c`, `CL_ParseServerMessage`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

A spectator's attack button turns on a camera that follows a player: it finds a place the
player can be seen from and moves the spectator there, or under `cl_chasecam` looks from the
player's own eyes. The server's half, `ptrack` and `clc_tmove`, is QW-13.13 and QW-11.6.

### Behaviour

- **QW-19.1** `CL_InitCam` registers "`cvar_t cl_hightrack = {"cl_hightrack", "0" };`" and
  "`cvar_t cl_chasecam = {"cl_chasecam", "0"};`", not archived. The camera's state is
  `cl_cam.c`'s statics, "`static vec3_t desired_position;`", "`static qboolean locked =
  false;`", "`static int oldbuttons;`", `cam_lastviewtime`, "`int spec_track = 0;`" and "`int
  autocam = CAM_NONE;`", which `CL_ClearState` does not clear, so they last from level to
  level. `cam_forceview` and `cam_viewangles` are written, but read only in code under `#if
  0`, so they change nothing.
- **QW-19.2** `CL_SendCmd` runs "`CL_BaseMove (cmd);`", whose "`VectorCopy (cl.viewangles,
  cmd->angles);`" takes the view before the camera moves it, then "`if (cl.spectator)
  Cam_Track(cmd);`", "`CL_FinishMove(cmd);`", whose "`VectorCopy (cl.viewangles,
  cmd->angles);`" after its first two commands of the level takes the view after, and
  "`Cam_FinishMove(cmd);`". `Cam_Track`: nothing for a player; "`if (cl_hightrack.value &&
  !locked) Cam_CheckHighTarget();`"; nothing more "`if (!autocam || cls.state !=
  ca_active)`"; a placed camera whose player has no name or is a spectator is unplaced, "`if
  (cl_hightrack.value) Cam_CheckHighTarget(); else Cam_Unlock();`", and nothing more. Else,
  of the frame "`cl.frames[cls.netchan.incoming_sequence & UPDATE_MASK]`", `player` is
  `spec_track`'s state and `self` the client's own: "`if (!locked || !Cam_IsVisible(player,
  desired_position)) { if (!locked || realtime - cam_lastviewtime > 0.1) { if
  (!InitFlyby(self, player, true)) InitFlyby(self, player, false); cam_lastviewtime =
  realtime; } } else cam_lastviewtime = realtime;`", and nothing more "`if (!locked ||
  !autocam)`". Then the command's moves are 0, "`cmd->forwardmove = cmd->sidemove =
  cmd->upmove = 0;`". Under `cl_chasecam` "`VectorCopy(player->viewangles,
  cl.viewangles); VectorCopy(player->origin, desired_position);`", and when
  "`memcmp(&desired_position, &self->origin, sizeof(desired_position)) != 0`", the
  coordinates' bits, `clc_tmove` and
  the three `MSG_WriteCoord`s of the position go on the reliable message and `self->origin`
  becomes it, "`// move there locally immediately`"; "`self->weaponframe =
  player->weaponframe;`". Otherwise `clc_tmove` goes "`if (len > 16) { // close enough?`",
  `len` the `vlen` from `self->origin` to `desired_position`, `self->origin` becomes
  `desired_position` whatever its distance, and `cl.viewangles` is `vectoangles` of
  "`player->origin`" less `desired_position`, "`cl.viewangles[0] = -cl.viewangles[0];`".
  `self` is the frame's own state, so the prediction (QW-14.14) moves from the new origin.
- **QW-19.3** `Cam_Lock (playernum)` writes `clc_stringcmd` and "`sprintf(st, "ptrack %i",
  playernum);`" on the reliable message, "`spec_track = playernum;`" and "`locked =
  false;`". `Cam_Unlock` does nothing without `autocam`; else writes `clc_stringcmd` and
  `"ptrack"`, "`autocam = CAM_NONE; locked = false;`". `Sbar_Changed` in both asks the bar
  to be drawn again.
- **QW-19.4** `InitFlyby (self, player, checkvis)` takes `AngleVectors` of `player->viewangles` with
  its pitch 0. It tries these in order, each sum left to right in floats:
  - `forward + up + right`, `forward + up - right`;
  - `forward + right`, `forward - right`;
  - `forward + up`, `forward - up`;
  - `up + right - forward`, `up - right - forward`;
  - "`// invert`" `-forward`, `forward`;
  - "`// invert`" `-right` and `right`.

  It starts with "`max = 1000;`". A try whose distance is below `max` makes it the new `max` and its
  place the best. "`if (max >= 1000) { ... return false; }`"; else "`locked = true; VectorCopy(vec,
  desired_position);`". `Cam_TryFlyby` normalizes the direction (`VectorNormalize`, a vector of
  length 0 left as it is) and traces "`VectorMA(player->origin, 800, vec, v);`" from the player,
  "`if (/*trace.inopen ||*/ trace.inwater) return 9999;`". It takes the trace's end as the place,
  and returns 9999 "`if (len < 32 || len > 800)`" of its `vlen` from the player. With `checkvis`,
  the distance becomes the place's from `self`, and a trace from `self->origin` to the place returns
  9999 "`if (trace.fraction != 1 || trace.inwater)`". Else it returns the distance. `Cam_IsVisible
  (player, vec)` is false "`if (trace.fraction != 1 || /*trace.inopen ||*/ trace.inwater)`" of a
  trace from the player to `vec`, or "`if (d < 16)`" of their `vlen`. Each trace is `Cam_DoTrace`,
  "`VectorCopy (vec1, pmove.origin); return PM_PlayerMove(pmove.origin, vec2);`": the player's box
  (QW-10.2) through `pmove.physents` as they are when `CL_SendCmd` runs, the world and the solid
  entities `CL_SetSolidEntities` set when the last packet entities were read, since each
  `CL_SetSolidPlayers` gives back "`pmove.numphysent = oldphysent;`". `vectoangles` is
  `PF_vectoangles`' (BUILTIN-6.5) and `vlen` `sqrt` of the float sum of the squares, stored in a
  float.
- **QW-19.5** `Cam_CheckHighTarget` takes the first slot, "`for (i = 0, max = -9999; i <
  MAX_CLIENTS; i++)`", "`if (s->name[0] && !s->spectator && s->frags > max)`"; with one,
  "`if (!locked || cl.players[j].frags > cl.players[spec_track].frags) Cam_Lock(j);`", else
  `Cam_Unlock`.
- **QW-19.6** `Cam_FinishMove` does nothing "`if (cls.state != ca_active)`" or for a player.
  With attack held: held last command too, nothing; else "`oldbuttons |= BUTTON_ATTACK;
  autocam++;`", and past `CAM_TRACK` `Cam_Unlock` and "`VectorCopy(cl.viewangles,
  cmd->angles);`", the angles not cut to 16 bits, and nothing more. With it not held,
  "`oldbuttons &= ~BUTTON_ATTACK; if (!autocam) return;`". Then "`if (autocam &&
  cl_hightrack.value) { Cam_CheckHighTarget(); return; }`". A placed camera returns while
  jump is held from the last command, "`// don't pogo stick`", and when jump is not held,
  "`oldbuttons &= ~BUTTON_JUMP;`"; a new press of jump is kept, "`oldbuttons |=
  BUTTON_JUMP;`". Then the slots from "`end = (spec_track + 1) % MAX_CLIENTS;`" when placed
  under `autocam`, else from `spec_track`, round to `end`, are searched for one with a name
  that is not a spectator, which `Cam_Lock` follows; "`// stay on same guy?`" `spec_track`
  again; with none "`Con_Printf("No target found ...\n"); autocam = locked = false;`". The
  buttons are `CL_FinishMove`'s, none in the first two commands of a level (QW-14.10).
- **QW-19.7** `CL_Disconnect` runs `Cam_Reset`, "`autocam = CAM_NONE; spec_track = 0;`",
  leaving `locked`, `oldbuttons` and `desired_position`.
- **QW-19.8** `Cam_DrawPlayer (playernum)` is false "`if (cl.spectator && autocam && locked
  && cl_chasecam.value && spec_track == playernum)`", and `CL_LinkPlayers` passes over such a
  player after its light, "`if (!Cam_DrawPlayer(j)) continue;`". `Cam_DrawViewModel` is true
  for a player and for a spectator "`if (autocam && locked && cl_chasecam.value)`";
  `R_DrawViewModel` draws no weapon "`if (!r_drawviewmodel.value || !Cam_DrawViewModel())`".
  The bar reads `autocam` and `spec_track` (QW-16.1, QW-16.4).
- **QW-19.9** The host gives the client its world's hulls once the model list is read
  (QW-14.13); until it has, `Cam_Track` does nothing past QW-19.2's first checks, as id's
  client, which loads the world before it is active, never meets.

## QW-20 The server's logs

Source: id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d, `QW/server/pr_cmds.c`
(`PF_logfrag`), `QW/server/sv_main.c` (`SV_CheckLog`, `SV_InitLocal`, `SV_Frame`),
`QW/server/sv_ccmds.c` (`SV_Logfile_f`, `SV_Fraglogfile_f`), `QW/server/sv_send.c`
(`Con_Printf`) and `QW/client/common.c` (`SZ_Print`, `SZ_GetSpace`).

- **QW-20.1** `PF_logfrag` returns unless both edicts are 1 to `MAX_CLIENTS`, 32; otherwise
  `s = va("\\%s\\%s\\\n",svs.clients[e1-1].name, svs.clients[e2-1].name);`, empty for a slot
  never connected, goes to the buffer being filled, `SZ_Print (&svs.log[svs.logsequence&1],
  s);`, and with a frag log file open to it, `fprintf (sv_fraglogfile, s); fflush
  (sv_fraglogfile);`. `s` is the format, so a name's `%%` is written as one `%`; any other
  conversion reads an argument the call does not pass, which is undefined. Not id's: such a
  conversion is written as it is.
- **QW-20.2** The two buffers are `byte log_buf[2][MAX_DATAGRAM]`, 1450 bytes each, with
  `allowoverflow = true`. `SZ_Print` adds the text and its 0 to an empty buffer, "`if (!buf->cursize
  || buf->data[buf->cursize-1])`", and otherwise over the trailing 0. When the text does not fit,
  `SZ_GetSpace` prints "`SZ_GetSpace: overflow\n`" with `Sys_Printf`, which no redirect or log file
  sees, and clears the buffer. The text written over the trailing 0 then starts one byte before the
  buffer, which keeps the text without its first byte. Before buffer 1 that byte is buffer 0's last;
  before buffer 0 it is the high byte of `svs.log[1].cursize`, which nothing reads before a swap
  sets it to 0.
- **QW-20.3** `SV_Frame` runs `SV_CheckLog` after `SV_CheckTimeouts`, paused or not. The
  buffer being filled is swapped "`if (sz->cursize > LOG_HIGHWATER || (realtime -
  svs.logtime > LOG_FLUSH && sz->cursize) )`", `LOG_HIGHWATER` 4096, past a buffer's size, and
  `LOG_FLUSH` `10*60`: `svs.logtime = realtime; svs.logsequence++;`, the other buffer's
  `cursize = 0` with its bytes left, and "`Con_Printf ("beginning fraglog sequence %i\n",
  svs.logsequence);`". `SV_InitLocal` starts `logsequence` at 1 and `logtime` at `realtime`,
  0. The buffers, the sequence and the files are `svs`'s and the server's, which no level
  clears.
- **QW-20.4** `fraglogfile` with a frag log file open prints "`Frag file logging off.`" and
  closes it. Otherwise it tries "`%s/frag_%i.log`" under `com_gamedir` for `i` 0 to 999,
  "`sv_fraglogfile = fopen (name, "r"); if (!sv_fraglogfile) { // can't read it, so create
  this one`": the first not there is created, and if it cannot be, or all 1000 are there, it
  prints "`Can't open any logfiles.`"; else "`Logging frags to %s.`".
- **QW-20.5** `logfile` with the log open prints "`File logging off.`", the log's last line,
  and closes it.
  Otherwise it prints "`Logging text to %s.`" of "`%s/qconsole.log`" under `com_gamedir`
  before it opens the file, `fopen (name, "w")`, and "`failed.`" when it cannot. While it is
  open, every `Con_Printf` not redirected is written to it too, "`if (sv_logfile) fprintf
  (sv_logfile, "%s", msg);`".

## QW-21 Out-of-band packets

Source: id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d, `QW/server/sv_main.c`
(`SV_ReadPackets`, `SV_ConnectionlessPacket`, `SVC_Ping`, `SVC_Status`, `SVC_Log`,
`SVC_GetChallenge`, `SVC_DirectConnect`, `Rcon_Validate`, `SVC_RemoteCommand`),
`QW/server/sv_send.c` (`SV_FlushRedirect`, `SV_BeginRedirect`, `SV_EndRedirect`),
`QW/client/net_chan.c` (`Netchan_OutOfBand`, `Netchan_OutOfBandPrint`), `QW/client/net_udp.c`
(`NET_CompareBaseAdr`, `NET_AdrToString`, `NET_StringToAdr`), `QW/client/common.c`
(`MSG_ReadStringLine`), `QW/client/protocol.h` and `QW/client/cl_main.c`
(`CL_ConnectionlessPacket`, `CL_ReadPackets`, `CL_CheckForResend`, `CL_SendConnectPacket`,
`CL_BeginServerConnect`, `CL_Disconnect`, `CL_Rcon_f`, `CL_Packet_f`).

- **QW-21.1** An address is `netadr_t`'s IPv4 address and port, written
  "`%i.%i.%i.%i:%i`" by `NET_AdrToString`; `NET_CompareBaseAdr` compares the IP alone. The
  server is at `127.0.0.1:27500`, `PORT_SERVER`. Not id's: the world's own clients and the
  preview host's are at `127.0.0.1` with port `27001` plus their slot and qport `1000` plus
  their slot, as the oracle's clients are; id's client takes a random `qport`, `port =
  ((int)(timeGetTime()*1000) * time(NULL)) & 0xffff;`.
- **QW-21.2** A packet whose first long is `-1` is out of band: `Netchan_OutOfBand` writes the
  header and the data, and `Netchan_OutOfBandPrint` its text without a 0. `SV_ReadPackets`
  reads each after the physics, in the order they came, before the world's own clients'
  packets in slot order; a packet that is not out of band from no client the server knows is
  passed over. `SV_ConnectionlessPacket` reads the first line, `MSG_ReadStringLine`, up to a 0,
  a new line, the end or 2047 bytes, and tokenizes it: "`ping`", or `A2A_PING` alone or before
  a new line, is answered `A2A_ACK` alone with no header, `NET_SendPacket (1, &data,
  net_from);`; `A2A_ACK` prints "`A2A_ACK from %s\n`"; `status`, `log`, `connect`,
  `getchallenge` and `rcon` are QW-21.4 to QW-21.9; anything else prints "`bad connectionless
  packet from %s:\n%s\n`" with the line.
- **QW-21.3** `SV_BeginRedirect (RD_PACKET)` gathers what `Con_Printf` prints in `outputbuf`,
  sent first when the two would pass `sizeof(outputbuf) - 1`, 7999 bytes; `SV_FlushRedirect`
  sends the header, `A2C_PRINT` and `outputbuf` with its 0, `NET_SendPacket (strlen(send)+1,
  send, net_from);`, so `SV_EndRedirect` sends an empty print when nothing was printed. The
  host's console prints of an `rcon`'s command are gathered too.
- **QW-21.4** `SVC_Status` prints, redirected to the asker, "`%s\n`" of the serverinfo. Then for
  each slot connected or spawned that is not a spectator it prints "`%i %i %i %i \"%s\" \"%s\" %i
  %i\n`":
  - its `userid` and `old_frags`;
  - "`(int)(realtime - cl->connection_started)/60`" and `SV_CalcPing`;
  - its name and userinfo `skin`;
  - `topcolor` and `bottomcolor`, each `atoi` held to 0 to 13.
- **QW-21.5** `getchallenge` looks through `svs.challenges`, `MAX_CHALLENGES` 1024 of them zeroed
  with `svs`, for the first with the asker's IP; with none, the oldest, the first whose `time`
  is least below `0x7fffffff`, becomes the asker's with "`(rand() << 16) ^ rand()`" and
  `time = realtime`, an `int`. The challenge is sent back as "`%c%i`", `S2C_CHALLENGE` and its
  number.
- **QW-21.6** `SVC_DirectConnect` refuses a protocol other than 28 with "`%c\nServer is version
  %4.2f.\n`", 2.40, sent back and "`* rejected connect from version %i\n`" printed. It reads the
  qport, the challenge and the userinfo. It refuses the challenge when the first challenge of the IP
  is another, "`Bad challenge.`", or there is none, "`No challenge for address.`". A wrong password
  prints "`%s:password failed\n`" and sends back "`server requires a password`", a wrong spectator
  password "`%s:spectator password failed\n`" and "`requires a spectator password`" (QW-9.5). After
  `userid++`, a slot not free whose client has the IP and "`cl->netchan.qport == qport || adr.port
  == cl->netchan.remote_address.port`" is, while connected, a "`%s:dup connect\n`" with `userid--`;
  else "`%s:reconnect\n`" and `SV_DropClient`. A server at its limit prints "`%s:full connect\n`"
  and sends back "`server is full`"; with no free slot it prints "`WARNING: miscounted available
  clients\n`". Otherwise the first free slot is the client's: `S2C_CONNECTION` is sent back, its
  link set up with the address and qport, and "`Spectator %s connected\n`" printed, or with
  `Con_DPrintf` "`Client %s connected\n`".
- **QW-21.7** `log [seq]`, `seq` -1 without one, is answered `A2A_NACK` alone "`if (seq ==
  svs.logsequence-1 || !sv_fraglogfile)`"; otherwise "`sending log %i to %s\n`" is printed with
  `Con_DPrintf` and "`stdlog %i\n`" of `svs.logsequence-1` with the text of that buffer read
  as a C string, `strcat`, and its 0 is sent with no header. A buffer 0 whose last byte an
  overflow of buffer 1 wrote (QW-20.2) runs on into buffer 1's text, past
  `data[MAX_DATAGRAM + 64]`, which is undefined; the simulation sends it all.
- **QW-21.8** **Withdrawn** 2026-12-05: it said every world's own client writes `new` on
  `S2C_CONNECTION`, but the oracle's client in a route sends its own `new` at the frame its
  schedule records, so writing one for it sent two; replaced by QW-21.17.
- **QW-21.9** `rcon <password> <command...>` prints "`Rcon from %s:\n%s\n`" with the packet's text
  after the header, `net_message.data+4`, when `rcon_password` is set and the first word is it,
  `Rcon_Validate`. Else it prints "`Bad rcon from %s:\n%s\n`". Then it goes on redirected to the
  asker. A bad one prints "`Bad rcon_password.\n`". A good one runs the words from the third, each
  followed by a space, `strcat (remaining, " ");`, at most 1023 bytes, on the server's console,
  `Cmd_ExecuteString (remaining);`.
- **QW-21.10** The client reads a packet out of band, `CL_ConnectionlessPacket`, by the byte after
  the header, `MSG_ReadByte`, printing "`%s: `" of the sender first. `S2C_CONNECTION` prints
  "`connection\n`"; a client not disconnected then prints "`Dup connect received. Ignored.\n`", and
  one disconnected sets its link up with the sender, `Netchan_Setup`, writes `new` on it, is
  `ca_connected`, prints "`Connected.\n`" and from then needs its `localid` for a client command,
  `allowremotecmd = false;`. `A2C_CLIENT_COMMAND` prints "`client command\n`" and ignores a sender
  not on this machine, "`Command packet from remote host. Ignored.\n`"; else it reads the command,
  at most 2047 bytes, and an id, its C white space trimmed. Once remote commands need it, an id that
  is not the `localid` setting is refused: with no `localid` "`Command packet received from local
  host, but no localid has been set.  You may need to upgrade your server browser.\n`" between two
  rules of `=`, else "`Invalid localid on command packet received from local host. \n|%s| !=
  |%s|\nYou may need to reload your server browser and QuakeWorld.\n`" between them and `localid`
  cleared. A command taken runs, `Cbuf_AddText`, and remote commands need the `localid` from then.
  The client answers these:
  - `A2C_PRINT` prints "`print\n`" and the string.
  - `A2A_PING` prints "`ping\n`" and sends back the header, `A2A_ACK` and a 0.
  - `S2C_CHALLENGE` prints "`challenge\n`", keeps `atoi` of the string as `cls.challenge` and sends
    the connect packet (QW-21.11).
  - Any other prints "`unknown:  %c\n`", -1 past the end as its low byte.

  Not id's: a client command packet's sender is on this machine when its IP is the loopback's, which
  the host's `net_local_adr` is.
- **QW-21.11** `CL_BeginServerConnect` sets `connect_time = 0` and runs `CL_CheckForResend`.
  `Host_Frame` runs that too while the client is disconnected, in place of `CL_SendCmd`. It does
  nothing in any of these cases:
  - `connect_time` is -1;
  - the client is not disconnected;
  - it is within 5 seconds of the last `connect_time` that is not 0.

  Else `connect_time` is now, "`Connecting to %s...\n`" is printed and `getchallenge\n` sent out of
  band to the server. `CL_SendConnectPacket` does nothing unless disconnected; else `connect_time`
  is now, `*ip` in the userinfo the server's address, `Info_SetValueForStarKey`, and "`connect %i %i
  %i \"%s\"\n`" of the protocol, `cls.qport`, the challenge and the userinfo is sent out of band.
  Not id's: the server's name is its address, so neither prints "`Bad server address`".
- **QW-21.12** `CL_ReadPackets` reads each packet out of band as QW-21.10 says, prints "`%s:
  Runt packet\n`" for one shorter than 8 bytes and passes it over, and parses one its link
  accepts, `Netchan_Process`, which notes `last_received = realtime`, as `Netchan_Setup` does.
  After them, a client not disconnected that has accepted nothing for longer than `cl_timeout`,
  60, prints "`\nServer connection timed out.\n`" and runs `CL_Disconnect`. Not id's: every
  packet is the server's, so none is "`sequenced packet without connection`", and the client's
  clock stands while the game the IDE holds does, so a game held at a breakpoint does not time
  out.
- **QW-21.13** `CL_Disconnect` sets `connect_time = -1` and stops every sound; a client not
  disconnected transmits `clc_stringcmd` and `drop` three times on its link and is
  disconnected; then `Cam_Reset` and `CL_StopUpload`. `svc_disconnect` runs it,
  `Host_EndGame`.
- **QW-21.14** The client's `rcon`, `CL_Rcon_f`, sends the header, "`rcon `", `rcon_password`, a
  space, then each word after the first and a space, with its 0, to the server while connected,
  else to `rcon_address`; with that empty it prints "`You must either be connected,\nor set the
  'rcon_address' cvar\nto issue rcon commands\n`". Its "`if (!rcon_password.string)`" is never
  true, so an empty password is sent. `packet <destination> <contents>`, `CL_Packet_f`, prints
  "`packet <destination> <contents>\n`" without exactly two words and "`Bad address\n`" for an
  address it cannot read; else it sends the header and the contents, each backslash before an
  `n` a new line, with no 0. A packet to the server's address reaches the server and one to a
  local client's that client, which reads it with the sender's address; one to any other address
  reaches no one. Not id's: `rcon_password` is one setting for the host's server and its
  clients; a client is connected for `rcon` while its slot is in use; an `rcon_address`
  `NET_StringToAdr` cannot read, which leaves id's `to` unset, sends nothing.
- **QW-21.15** `NET_StringToAdr` takes the text up to the first `:` as the IP and `htons (atoi
  (...))` of the text after each `:`, the last one's standing, as the port, 0 without one. An IP
  that starts with a digit is `inet_addr`'s; any other is a host name for `gethostbyname`. Not id's:
  `inet_addr` is read as four numbers 0 to 255 between dots, its other forms being the C library's.
  Anything else gives `INADDR_NONE`, 255.255.255.255. A host name is not looked up, and the address
  cannot be read. A text past `copy[128]` is read whole.
- **QW-21.16** Not id's: the host's first player's client connects as id's does,
  `CL_BeginServerConnect`, from its address (QW-21.1) while the level loads, the server reading
  each of its packets out of band as it is sent rather than at its next frame: `getchallenge`,
  then `connect`. A client that connected with a `connect` packet drives its own link, which
  the server does not model. The other local players and the bots connect as QW-21.17 says.
- **QW-21.17** The world's own client of a slot, the oracle's in a route and the host's local
  players and bots, sends its steps out of band from its address (QW-21.1): `getchallenge`, keeping
  the `S2C_CHALLENGE` number it reads as `cls.challenge`, then `CL_SendConnectPacket`'s "`connect %i
  %i %i \"%s\"\n`" of the protocol, its qport, the challenge and its userinfo; told to connect with
  no challenge read, it asks for one first. On `S2C_CONNECTION`, `CL_ConnectionlessPacket` writes
  "`new`" on its link. The host's local players and bots write it then. The oracle's client in a
  route sends it as its schedule's own step, as the oracle's trace recorded it, and so writes none
  on connecting.

## QW-22 The level change

Source: id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d, `QW/server/sv_ccmds.c`
(`SV_Map_f`), `QW/server/sv_init.c` (`SV_SaveSpawnparms`, `SV_SpawnServer`),
`QW/server/sv_send.c` (`SV_BroadcastCommand`, `SV_SendMessagesToAll`,
`SV_UpdateToReliableMessages`), `QW/server/pr_cmds.c` (`PF_changelevel`) and
`QW/client/cl_main.c` (`CL_Changing_f`, `CL_Reconnect_f`).

- **QW-22.1** The server's `map` takes exactly one word: "`if (Cmd_Argc() != 2)`" it prints
  "`map <levelname> : continue game on a new level\n`". The level must be on the search path,
  `COM_FOpenFile` of "`maps/%s.bsp`", or it prints "`Can't find %s\n`" of that name and the
  server goes on. `PF_changelevel`'s "`map %s\n`" (QW-3.9) comes here too.
- **QW-22.2** Otherwise `SV_BroadcastCommand ("changing\n")` writes `svc_stufftext` and the
  text to `sv.reliable_datagram`, and `SV_SendMessagesToAll` marks every slot not free, "`if
  (c->state) c->send_message = true;`", and runs `SV_SendClientMessages`, so each client
  connected or spawned is sent it now; then `SV_SpawnServer` starts the level.
- **QW-22.3** `SV_SpawnServer` first runs `SV_SaveSpawnparms`: `svs.serverflags` is the
  progs' `serverflags`, and each slot "`if (host_client->state != cs_spawned) continue;`"
  "needs to reconnect", `cs_connected`, and with `self` its edict `SetChangeParms` runs and
  `parm1` to `parm16` become its `spawn_parms`. A slot connected and not spawned keeps the
  parms it had.
- **QW-22.4** `svs.clients` is `svs`'s, which no level clears: each slot's state, its link,
  with the channel's sequences, address and qport, its userinfo, name, `spectator`, `userid`,
  `spawn_parms` and the rest go on. `SV_SpawnServer` gives each slot its edict again, the one
  of its number, and `old_frags = 0`. The client goes on too, its channel and its userinfo
  kept.
- **QW-22.5** Once the level has spawned, `SV_Map_f` runs `SV_BroadcastCommand
  ("reconnect\n")`, which the next `SV_SendClientMessages` sends every client connected or
  spawned: "`reliables go to all connected or spawned`".
- **QW-22.6** The client's `changing`, `CL_Changing_f`, does nothing "`if (cls.download)`";
  otherwise it stops every sound, sets `cl.intermission = 0`, puts itself back to
  `ca_connected`, "not active anymore, but not disconnected", and prints "`\nChanging
  map...\n`". Its `reconnect`, `CL_Reconnect_f`, does nothing while downloading; otherwise it
  stops every sound and, while `ca_connected`, prints "`reconnecting...\n`" and writes `new` on
  its channel; in any other state it runs `CL_Disconnect` and `CL_BeginServerConnect`, or with
  no `cls.servername` prints "`No server to reconnect to...\n`". The signon then runs again,
  its `prespawn` sending the new map's `checksum2`, `cl.worldmodel->checksum2`. Not id's: every
  client has its server's address, so "`No server to reconnect to...`" is never printed.
- **QW-22.7** `begin`, `SV_Begin_f`, copies the slot's `spawn_parms` to `parm1` to `parm16`
  before `ClientConnect`, or a spectator's `SpectatorConnect`, so what a player carried goes on
  to the next level.
- **QW-22.8** Not id's: id's QuakeWorld has no bots. A bot the host drives, which has no client
  to read the `reconnect`, sends at once what id's client would on it: `new`, then its signon
  commands (BOT-1.2).

## QW-23 The server's operator commands

Source: id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d, `QW/server/sv_main.c`
(`SV_Frame`, `SV_ReadPackets`, `Master_Heartbeat`, `Master_Shutdown`, `StringToFilter`,
`SV_AddIP_f`, `SV_RemoveIP_f`, `SV_ListIP_f`, `SV_WriteIP_f`, `SV_SendBan`, `SV_FilterPacket`,
`SV_FinalMessage`, `SV_Shutdown`, `SV_InitLocal`), `QW/server/sv_ccmds.c`
(`SV_InitOperatorCommands`, `SV_SetMaster_f`, `SV_Heartbeat_f`, `SV_SetPlayer`, `SV_God_f`,
`SV_Noclip_f`, `SV_Give_f`, `SV_Kick_f`, `SV_Status_f`, `SV_ConSay_f`, `SV_Quit_f`,
`SV_Floodprot_f`, `SV_Floodprotmsg_f`), `QW/server/server.h` (`svstats_t`, `STATFRAMES`) and
`QW/server/sv_user.c` (`SV_Say`).

- **QW-23.1** `svs.stats` times each frame with the host's clock, `start = Sys_DoubleTime ();
  svs.stats.idle += start - end;` and at its end `svs.stats.active += end-start;`, counts the
  client packets read, `svs.stats.packets++;`, and every `#define STATFRAMES 100` frames
  latches the three, `if (++svs.stats.count == STATFRAMES)`, and starts them again. Not id's
  structure: the times are the host's wall clock, which the simulation never reads; only
  `status` prints them (QW-23.6).
- **QW-23.2** `setmaster` forgets the masters, then reads each word after it:
  - `none` or an address `NET_StringToAdr` cannot read prints `"Setting nomaster mode.\n"` and
    stops, keeping those already named.
  - Else a port of 0 becomes `PORT_MASTER`, 27000. It prints `"Master server at %s\n"` and `"Sending
    a ping.\n"` and sends the master `A2A_PING` and a 0, `data[0] = A2A_PING; data[1] = 0;`.

  Then `svs.last_heartbeat = -99999;`, and `heartbeat` sets it to -9999, so the next frame sends
  one. `Master_Heartbeat`, at the end of each frame, does nothing `if (realtime - svs.last_heartbeat
  < HEARTBEAT_SECONDS)`, 300. Else it does these:
  - It sets `last_heartbeat` to `realtime`, counts the clients connected or spawned and adds one to
    `svs.heartbeat_sequence`.
  - It sends each master with a port `"%c\n%i\n%i\n"` of `S2M_HEARTBEAT`, `'a'`, the count and the
    clients, printing `"Sending heartbeat to %s\n"`.

  `Master_Shutdown`, as the server shuts down, sends each `"%c\n"` of `S2M_SHUTDOWN`, `'C'`, printed
  the same. There are `MAX_MASTERS`, 8, masters; past the eighth word id's `master_adr[i-1]` writes
  beyond the array, so the words past it are not read.
- **QW-23.3** A filter is a mask and a compare, read by `StringToFilter`. It is up to four numbers,
  each the digits at the text's start, `atoi` of them stored in a byte and masked `255` when not 0.
  One byte is passed over after each, `if (!*s) break; s++;`. Text not starting with a digit where a
  number is wanted prints `"Bad filter address: %s\n"` of what is left. `addip` takes the first
  entry whose compare is `0xffffffff`, or a new one while there are fewer than `MAX_IPFILTERS`,
  1024, or prints `"IP filter list is full\n"`; a bad address leaves the entry taken,
  `ipfilters[i].compare = 0xffffffff;`, its mask as it was. `removeip` removes the first entry with
  the same mask and compare, printing `"Removed.\n"`, or `"Didn't find %s.\n"`. `listip` prints
  `"Filter list:\n"` and each compare, `"%3i.%3i.%3i.%3i\n"`, and `writeip` prints `"Writing %s.\n"`
  of `listip.cfg` under `com_gamedir` and writes `"addip %i.%i.%i.%i\n"` of each, or prints
  `"Couldn't open %s\n"`. `SV_FilterPacket` checks every packet the server reads, out of band or a
  client's. An address an entry matches, `(in & ipfilters[i].mask) == ipfilters[i].compare`, gets
  `return filterban.value;` and any other `return !filterban.value;`, the float made a `qboolean` by
  truncation. `filterban` is 1 unless set. A refused packet is answered `SV_SendBan`'s `A2C_PRINT`
  of `"\nbanned.\n"` and read no further.
- **QW-23.4** `god`, `noclip` and `give` print `"You must run the server with -cheats to enable this
  command.\n"` unless the server started with `-cheats`, which sets `sv_allow_cheats` and the
  serverinfo's `*cheats` to `ON`. Each then finds its player by `SV_SetPlayer`: the client in use
  whose `userid` is the first word's `atoi`, or `"Userid %i is not on the server\n"`. These are each
  told at `PRINT_HIGH`:
  - `god` toggles the player's `FL_GODMODE` and tells it `"godmode ON\n"` or `"godmode OFF\n"`.
  - `noclip` sets its `movetype` to `MOVETYPE_NOCLIP`, or back to `MOVETYPE_WALK` when it was, and
    tells it `"noclip ON\n"` or `"noclip OFF\n"`.

  `give` gives its item and value as Quake's `give` does (PHYS-11.6), from the words one on.
- **QW-23.5** `kick` finds the client in use whose `userid` is the word's `atoi`, broadcasts
  `"%s was kicked\n"` at `PRINT_HIGH`, prints `"You were kicked from the game\n"` to it,
  "because the dropped client won't get the SV_BroadcastPrintf message", and drops it,
  `SV_DropClient`; with none it prints `"Couldn't find user number %i\n"`.
- **QW-23.6** `status` prints `"net address      : %s\n"` of the server's address, `"cpu utilization
  : %3i%%\n"` of `100*latched_active` over the latched time, `"avg response time: %i ms\n"` of
  `1000*latched_active / STATFRAMES` and `"packets/frame    : %5.2f (%d)\n"` of the packets over the
  frames and `num_prstr` (QW-4.3), each worked in double and stored as a float. Redirected, to a
  client or an `rcon`, "most remote clients are 40 columns". There is a header of three lines, and
  for each slot in use:
  - `"%-16.16s  "` of the name, `"%6i %5i"` of the userid and frags, `" (s)\n"` for a spectator or
    `"\n"`;
  - `"  %-16.16s"` of the address without its port;
  - `"CONNECTING\n"`, `"ZOMBIE\n"` or `"%4i %4i %5.2f\n"` of the rate, `(int)(1000*frame_rate)`, the
    ping, `SV_CalcPing`, and the drops, `100.0*drop_count / incoming_sequence`.

  On the console there is a header of two lines, and for each slot:
  - `"%5i %6i "` of the frags and userid;
  - the address and the name each padded with spaces to 16 and not cut;
  - `"CONNECTING\n"`, `"ZOMBIE\n"` or `"%4i %4i %3.1f %4i"` of the rate, ping, drops and qport and
    the same end.

  A blank line follows.
- **QW-23.7** The console's `say`, with a word after it, sends `"console: "`, `Cmd_Args()` with
  the quotes around it taken off, `if (*p == '"') { p++; p[Q_strlen(p)-1] = 0; }`, and `"\n"` to
  each spawned client at `PRINT_CHAT`. `quit` runs `SV_FinalMessage ("server shutdown\n")`,
  which sends each spawned client, unreliably, `svc_print` at `PRINT_HIGH` of the text and
  `svc_disconnect`; prints `"Shutting down.\n"`; and `SV_Shutdown` runs `Master_Shutdown` and
  closes the logs, then the host quits. id's `SV_Shutdown` closes the frag log and then sets
  `sv_logfile` to `NULL` where it means `sv_fraglogfile`; the process ends at once either way.
- **QW-23.8** `say`'s flood protection (QW-13.11) is `fp_messages`, `fp_persecond` and
  `fp_secondsdead`, 4, 4 and 10, and `fp_msg`, empty. `floodprot` does one of these:
  - Alone it prints `"Current floodprot settings: \nAfter %d msgs per %d seconds, silence for %d
    seconds\n"`. With `fp_messages` 0 it prints `"No floodprots enabled.\n"` and goes on to the
    usage.
  - With other than three words it prints `"Usage: floodprot <# of messages> <per # of seconds>
    <seconds to silence>\n"` and `"Use floodprotmsg to set a custom message to say to the
    flooder.\n"`.
  - A number not above 0 prints `"All values must be positive numbers\n"` and a first above 10 `"Can
    only track up to 10 messages.\n"`.
  - Else it sets the three.

  `floodprotmsg` alone prints `"Current msg: %s\n"`, with one word sets `fp_msg` to it, and with
  more prints `"Usage: floodprotmsg \"<message>\"\n"`. A flooder is told `"FloodProt: %s\n"` of
  `fp_msg` when it is set. `fp_msg` holds 254 bytes and its `sprintf` writes past them, so a longer
  message is cut to 254.

## QW-24 The client's downloads and game directory

Source: id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d, `QW/client/cl_parse.c`
(`CL_CheckOrDownloadFile`, `Model_NextDownload`, `Sound_NextDownload`, `CL_RequestNextDownload`,
`CL_ParseDownload`, `CL_ParseServerData`), `QW/client/cl_main.c` (`CL_Download_f`,
`CL_Disconnect`, `CL_Changing_f`, `CL_Reconnect_f`), `QW/client/common.c` (`COM_Gamedir`,
`COM_CreatePath`, `COM_StripExtension`) and `QW/client/console.c` (`Con_DrawConsole`).

- **QW-24.1** A download is `cls.download`, the file being written; `cls.downloadtype`,
  `dl_none`, `dl_single`, `dl_skin`, `dl_model` or `dl_sound`; `cls.downloadnumber`, the list's
  entry it is at; `cls.downloadname` and `cls.downloadtempname`; and `cls.downloadpercent`. They
  belong to the connection, not the level: the serverdata's `CL_ClearState` keeps them.
  `CL_Disconnect` closes the file, "`if (cls.download) { fclose(cls.download); cls.download =
  NULL; }`", and `changing` and `reconnect` do nothing while one is open (QW-22.6).
- **QW-24.2** `CL_CheckOrDownloadFile (filename)` takes a name one of these ways:
  - It prints "`Refusing to download a path with ..\n`" for a name with `..` and counts it as there.
  - A file `COM_FOpenFile` finds is there.
  - Else it prints "`Downloading %s...\n`" and says a download started. It names the temporary file
    the name to its first `.` and `.tmp`, `COM_StripExtension (cls.downloadname,
    cls.downloadtempname); strcat (cls.downloadtempname, ".tmp");`. It writes `download %s` of the
    name and counts the entry, `cls.downloadnumber++;`.

  The search path is the host's, which the client and its server share, so a file is fetched only
  when neither has it.
- **QW-24.3** `svc_soundlist` and `svc_modellist`, once their list is whole, start their check
  from entry 0, `cls.downloadnumber = 0;`. `Sound_NextDownload` prints "`Checking
  sounds...\n`" at entry 0, then from entry 1 checks `sound/%s` of each name, stopping at one
  that starts a download; with all there it asks for `modellist %i 0`. `Model_NextDownload`
  prints "`Checking models...\n`" the same way, passes over a name starting `*`, "`inline brush
  model`", and checks the rest; with all there, a model `Mod_ForName` cannot load prints
  "`\nThe required model file '%s' could not be found or downloaded.\n\n`" and "`You may need
  to download or purchase a %s client pack in order to play on this server.\n\n`" of
  `gamedirfile`, and disconnects; else the level starts as QW-14.2 says. `CL_RequestNextDownload`
  goes on with the check its type names: nothing for `dl_single`, `Skin_NextDownload` (QW-25.4),
  `Model_NextDownload` or `Sound_NextDownload`, and for `dl_none` "`Unknown download
  type.\n`" under `developer`.
- **QW-24.4** `svc_download` is a short size, a byte percent and the size's bytes. A size of -1
  prints "`File not found.\n`" (and "`cls.download shouldn't have been set\n`" when a file is open,
  which it closes) and goes on to the next file. Otherwise the file is opened if it is not yet:
  `%s/%s` of `com_gamedir` and the temporary name, or `qw/%s` for a name starting `skins/`, its
  directories made, `COM_CreatePath`, from the path's second character; one that cannot be opened
  skips the bytes, prints "`Failed to open %s\n`" of the temporary name and goes on. The bytes are
  written. A percent other than 100 is kept and `nextdl` written. At 100 the file is closed and the
  next file asked for. When the temporary name is not the name, it is first renamed to it under the
  same directory, "`failed to rename.\n`" when it cannot be. Two things are not id's:
  - A size below -1 ends the connection as a read past the message's end does, where id's `fwrite`
    takes it as a huge count.
  - `qw/` is under the base directory, which id's working directory is. So the search path finds it
    whatever the host's working directory.
- **QW-24.5** `download <datafile>`, `CL_Download_f`, prints "`Must be connected.\n`" while
  disconnected and "`Usage: download <datafile>\n`" without exactly one word. Else it makes each
  directory of `%s/%s` of `com_gamedir` and the word, and opens that file under its own name as both
  names. It sets `dl_single` and forwards "`download %s\n`" of the word. The server's chunks then
  fill the file (QW-24.4).
- **QW-24.6** The serverdata's game directory, compared without case with `gamedirfile`, writes the
  configuration first when it differs, `Host_WriteConfiguration ();`. It then runs `COM_Gamedir`:
  - A name with `..`, `/`, `\` or `:` prints "`Gamedir should be a single filename, not a path\n`"
    and changes nothing.
  - The same name, compared with case, does nothing.
  - Else `gamedirfile` is the name, and the cache is flushed, `Cache_Flush ()`, so every skin is
    read again (QW-25.3). `com_gamedir` is `%s/%s` of `com_basedir` and the name unless it is `id1`
    or `qw`, which "`return;`" before it is set.

  When the name differed and `com_gamedir` has a `config.cfg`, the client runs "`cl_warncmd 0\n`",
  "`exec config.cfg\n`", "`exec frontend.cfg\n`" and "`cl_warncmd 1\n`". Not id's: the search path
  is the host's, so the game directory changes where the client writes, not what it reads.
- **QW-24.7** While a file downloads, `Con_DrawConsole` draws a bar 14 pixels above the console's
  bottom, from the second character's column:
  - the name after its last `/`, with `x = con_linewidth - ((con_linewidth * 7) / 40)` and a bar `y
    = x - strlen(text) - 8` long;
  - for a name over `i = con_linewidth/3` characters, its first `i` and `...` and `y = x - i - 11`;
  - then `: `, `\x80`, `y` of `\x81` with `\x83` at `n = y * cls.downloadpercent / 100`, 0 at 0
    percent, `\x82`, and " `%02d%%`" of the percent.

## QW-25 Player skins

Source: id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d, `QW/client/skin.c`
(`Skin_Find`, `Skin_Cache`, `Skin_NextDownload`, `Skin_Skins_f`, `Skin_AllSkins_f`),
`QW/client/cl_parse.c` (`CL_ProcessUserInfo`, `CL_NewTranslation`), `QW/client/cl_ents.c`
(`CL_LinkPacketEntities`, `CL_LinkPlayers`), `QW/client/gl_rmisc.c` (`R_TranslatePlayerSkin`)
and `QW/client/gl_rmain.c` (`R_DrawAliasModel`).

- **QW-25.1** The client keeps up to `MAX_CACHED_SKINS` 128 skins, each a name of at most 15
  characters, `char name[16];`, and its pixels or that its read failed, `skin->failedload`;
  `allskins` names one skin for every player when set. `baseskin`, `base`, and `noskins`, 0,
  are its settings.
- **QW-25.2** `Skin_Find (sc)` names the player's skin `allskins`, else the userinfo's `skin`, else
  `baseskin`; `base` for a name with `..` or starting with `.`; to its first `.`. A cached skin of
  that name, compared whole with the cache's 15 characters, is the player's and read, `Skin_Cache`.
  With none, a full cache runs `Skin_Skins_f`, "`ran out of spots, so flush everything`". Otherwise
  the name, cut to 15 characters, is cached unread at the end. A player's userinfo runs `Skin_Find`
  while the client is active, `if (cls.state == ca_active)`, and then `CL_NewTranslation`, which in
  GLQuakeWorld is `R_TranslatePlayerSkin` (QW-25.6).
- **QW-25.3** `Skin_Cache (skin)` reads nothing while a skin downloads, "`use base until
  downloaded`", under `noskins.value==1`, "`So NOSKINS > 1 will show skins, but not download new
  ones.`", or once the read failed; a read skin is its pixels. Else it loads `skins/%s.pcx`; one not
  there prints "`Couldn't load skin %s\n`" and loads `baseskin`'s, and with that not there either
  the read fails. A file whose header is not `manufacturer` 0x0a, `version` 5, `encoding` 1 and
  `bits_per_pixel` 8, or whose `xmax` is 320 or more or `ymax` 200 or more, fails and prints "`Bad
  skin %s\n`" of the name loaded. Otherwise the pixels, 320 by 200 from 0, are read from byte 128
  for each row `y<pcx->ymax` and each `x<=pcx->xmax`. A byte with `(dataByte & 0xC0) == 0xC0` is a
  run of its low six bits of the next byte, any other a run of one. Each of these fails and prints
  "`Skin %s was malformed.  You should delete it.\n`":
  - a read once past the file, `raw - (byte*)pcx > com_filesize`, the byte at its end reading
    `COM_LoadTempFile`'s 0;
  - a run with `runLength + x > pcx->xmax + 2`, "`skin sanity check`";
  - a last read past the file.

  Not id's: a skin read is kept until the game directory changes (QW-24.6), where id's cache may
  free it under memory pressure and read it again.
- **QW-25.4** `skins`, `Skin_Skins_f`, empties the cache and runs `Skin_NextDownload` from
  player 0 with `dl_skin`; `allskins`, `Skin_AllSkins_f`, sets `allskins` to its word and does
  the same. `Skin_NextDownload` prints "`Checking skins...\n`" at player 0; for each player
  with a name from the one it is at it runs `Skin_Find` and, unless `noskins`, checks
  `skins/%s.pcx` of the skin's name (QW-24.2), stopping at one that starts a download. With
  every one there it sets `dl_none`, reads each named player's skin, `Skin_Cache`, and forgets
  it, GLQuakeWorld's `sc->skin = NULL;`, and a client not yet active asks to begin, "`get next
  signon phase`", `begin %i` of `cl.servercount`. Not id's: a full cache met in the check runs
  `Skin_Skins_f`, whose own check goes through every player, and the check it was in stops
  there, where id goes on with `sc->skin` NULL.
- **QW-25.5** A skin downloaded is written under `qw/skins/` (QW-24.4), whatever the game
  directory, and its check goes on from the player after.
- **QW-25.6** GLQuakeWorld's `R_TranslatePlayerSkin (playernum)` does nothing for a player with no
  name. A player whose skin's name is the userinfo's `skin` to its first `.`, `!stricmp(s,
  player->skin->name)`, forgets its skin. The player's texture is made again when its colours are
  not those last made, or it has no skin. The colours are kept and each clamped to 0 to 13, and its
  skin is found when it has none. Its texture, `playertextures + playernum`, is made from the skin's
  pixels, 320 wide, or with none read the player model's own skin, 296 wide: `scaled_width` 512 and
  `scaled_height` 256, each shifted down by `(int)gl_playermip.value`, row `i` read from
  `inwidth*(i*tinheight/scaled_height)` and texel `j` at `frac>>16`, `frac` from `fracstep >> 1` by
  `fracstep = tinwidth*0x10000/scaled_width`, `tinwidth` 296 and `tinheight` 194, through
  REND-4.13's table of the colours, with one level. Not id's: a `gl_playermip` that leaves no texel,
  or a negative one, makes no texture, where id divides by zero.
- **QW-25.7** Two kinds of thing are a player's, `ent->scoreboard`:
  - a packet entity drawn with `progs/player.mdl` whose colormap is that player's, `if (s1->colormap
    && (s1->colormap < MAX_CLIENTS) && !strcmp(ent->model->name,"progs/player.mdl"))`;
  - the player drawn with the player model, `if (state->modelindex == cl_playerindex)`.

  `R_DrawAliasModel` binds its texture "`if (currententity->scoreboard && !gl_nocolors.value)`",
  first finding the player's skin and making the texture when it has none. Not id's: the skin is
  found for each such entity the frame links, before the renderer culls any, where id finds it only
  for one it draws; the texture is the same.

## QW-26 Demos

Source: id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d, `QW/client/cl_demo.c`
(`CL_StopPlayback`, `CL_WriteDemoCmd`, `CL_WriteDemoMessage`, `CL_GetDemoMessage`,
`CL_GetMessage`, `CL_Stop_f`, `CL_WriteRecordDemoMessage`, `CL_WriteSetDemoMessage`,
`CL_Record_f`, `CL_ReRecord_f`, `CL_PlayDemo_f`, `CL_FinishTimeDemo`, `CL_TimeDemo_f`),
`QW/client/cl_main.c` (`CL_Disconnect`) and `QW/client/common.c` (`COM_DefaultExtension`).

- **QW-26.1** A `.qwd` file is a run of records, each `(float)realtime` as the client had it, a type
  byte and a body:
  - `dem_cmd` 0: the `usercmd_t` sent as it lies in memory, then the view's three angles,
    `cl.viewangles`. It is `msec`, three bytes of padding, the three angles as floats, the three
    moves as shorts, the buttons and the impulse;
  - `dem_read` 1: a long size and that many bytes of a packet;
  - `dem_set` 2: the channel's outgoing and incoming sequences as longs.

  Each number is little-endian.
- **QW-26.2** While recording, `CL_GetMessage` writes each packet it reads, `CL_WriteDemoMessage
  (&net_message);`, out-of-band packets included, and `CL_SendCmd` writes each command it sends
  after making it, `if (cls.demorecording) CL_WriteDemoCmd(cmd);`, and asks for no delta, "`if
  (cls.demorecording) ... no delta`" (QW-14.10). The client writes through the host's files,
  `fwrite` to the file `fopen` made.
- **QW-26.3** `record` takes one word, else prints "`record <demoname>\n`"; a client not active,
  `cls.state != ca_active`, prints "`You must be connected to record.\n`". A recording already made
  is stopped (QW-26.4). The file is `%s/%s` of `com_gamedir` and the word, `COM_DefaultExtension
  (name, ".qwd")`: `.qwd` is added unless the last part of the path has a `.`, looking back from its
  end to a `/` or the path's first character, which is not looked at. One that cannot be made prints
  "`ERROR: couldn't open.\n`"; else "`recording to %s.\n`" and the start:
  - `svc_serverdata` of `PROTOCOL_VERSION`, the server count, `gamedirfile`, the player's number
    with the spectator bit, the level's name and the ten move variables;
  - `svc_cdtrack` 0, "`none in demos`", and `svc_stufftext` of `fullserverinfo "%s"\n`;
  - the sound and model lists from their first name, each cut into parts when the message passes
    `MAX_MSGLEN/2`;
  - each static entity, its model the first of `cl.model_precache` from 1 with its name, the first
    past the list for none and 0 at `MAX_MODELS`;
  - each baseline that is not all zeros, then `cmd spawn %i 0\n` of the server count;
  - for each of the `MAX_CLIENTS` players its frags, ping, loss, entry time and userinfo;
  - the 64 light styles;
  - each of the `MAX_CL_STATS` stats as `svc_updatestatlong`;
  - `skins\n`.

  Each message is a `dem_read` whose packet starts with its own sequence from 1, twice,
  `CL_WriteRecordDemoMessage (&buf, seq++);`, written when it passes `MAX_MSGLEN/2` and at the end
  of each part; the last record is a `dem_set` of the channel's sequences. Not id's: a start whose
  light styles pass `MAX_MSGLEN` is written whole, where id's `SZ_GetSpace` stops the program.
- **QW-26.4** `stop` prints "`Not recording a demo.\n`" with no recording; else it writes an
  out-of-band message, a sequence of -1, "`-1 sequence means out of band`", with `svc_disconnect`
  and `EndOfDemo`, closes the file and prints "`Completed demo\n`". `CL_Disconnect` of a connected
  client, `cls.state != ca_disconnected`, stops its recording. `rerecord` takes one word, else
  prints "`rerecord <demoname>\n`". It stops a recording, opens the file as `record` does with the
  same messages and starts recording. It then disconnects and connects again, `CL_Disconnect();
  CL_BeginServerConnect();`. On a connected client that disconnect stops the new recording at once,
  which then holds `EndOfDemo` alone, as id's does. Not id's: the host always names its server, so
  "`No server to reconnect to...\n`" is never printed.
- **QW-26.5** `playdemo` takes one word, else prints "`play <demoname> : plays a demo\n`";
  `CL_Disconnect` stops a recording, and the demo is the word with `.qwd` added as in QW-26.3,
  "`Playing demo from %s.\n`", read from the search path; one not there prints "`ERROR: couldn't
  open.\n`" and stops the demo loop. Played, the client is at `ca_demostart` with a new channel and
  `realtime` 0, and `CL_GetMessage` reads `CL_GetDemoMessage` in the server's place, sending
  nothing, "`sendcmds come from the demo`". A record is read when its time has come: not paused and
  on the server, `cls.state >= ca_onserver`, a record more than a second ahead sets `realtime =
  demotime - 1.0` and waits, and one ahead waits; otherwise `realtime = demotime`, "`we're
  warping`". Each record is played so:
  - A `dem_cmd` is the command of the frame `outgoing_sequence & UPDATE_MASK`, sent at `demotime`
    with no reply yet, the outgoing sequence one on, and the view's angles.
  - A `dem_read` past `MAX_MSGLEN` stops the program, "`Demo message > MAX_MSGLEN`", and is
    otherwise read as the server's packet.
  - A `dem_set` sets both sequences.
  - Any other type prints "`Corrupted demo.\n`" and stops.

  A record cut short by the file's end, a negative size among them, stops the demo,
  `CL_StopPlayback`, which leaves the client `ca_disconnected`. A demo's serverdata may be of
  protocol 26 to 28, "`allow 2.2 and 2.29 demos to play`"; a server's only 28. Not id's: a time read
  past the file's end stops the demo, where id goes on with the time it had.
- **QW-26.6** Not id's: the host has no world without a map. So a demo plays over the map of its
  first model list, `maps/<map>.bsp`, found by reading the demo through with every model there. The
  host's server stands still while it plays, and the map played before starts again when it ends. A
  model list of another map has that map loaded and the demo read again from the record of its
  serverdata. A demo that names no map prints "`ERROR: demo "%s" names no map\n`".
- **QW-26.7** `timedemo` takes one word, else prints "`timedemo <demoname> : gets demo speeds\n`",
  and plays the demo one record time a frame. The first record's time is kept, `cls.td_lastframe`. A
  record of a later time waits for the next frame, "`allready read this frame's message`". Each
  frame runs as soon as the last, with no `cl_maxfps`. Its clock starts on the first frame the
  client is active, `cls.td_starttime = Sys_DoubleTime (); cls.td_startframe = host_framecount;`,
  and when the demo stops `CL_FinishTimeDemo` prints "`%i frames %5.1f seconds %5.1f fps\n`" of
  `(host_framecount - cls.td_startframe) - 1`, the seconds since, 1 for none, `if (!time) time =
  1;`, and their rate.
