# QuakeWorld

Prefix: `QW` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what id's QuakeWorld server does that WinQuake does not, as implemented by `QW/server/`
in [id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`, the same commit as WinQuake's specs. QuakeWorld is a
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

`qw-qc/qwprogs.dat` at the same commit, read on 2026-12-02: header version 6, CRC 54730, 194
entity fields; its global definitions put `self` at 28, `newmis` at 33 and `SetChangeParms` at
89, and its field definitions `lastruntime` at 8 and `noise3` at 101, every system name at the
slot the tables above give.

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
  game as the one it replaces, since the two games keep different client slots and arrays; one
  for the other game is refused, and the map is loaded again instead.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `QW_LIMIT_MAX_EDICTS` | 768 | `QW/client/bothdefs.h`, `MAX_EDICTS` |
| `QW_LIMIT_MAX_CLIENTS` | 32 | `QW/client/protocol.h`, `MAX_CLIENTS` |
| `QW_EDICT_MAX_FIELDS` | 699026 | QW-2.3 |

## QW-3 The builtin table

**Source:** `QW/server/pr_cmds.c`, `pr_builtin`, `pr_numbuiltins`, `PF_Fixme`, `PF_logfrag`,
`PF_stof`, `PF_setmodel`, `PF_setsize`, `PF_sound`; `QW/server/sv_send.c`, `SV_StartSound`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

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
  svs.clients[e2-1].name);`, which the simulation does not keep. `infokey` and `multicast` read
  and write the server's info strings and network buffers, and are specified with the server.
- **QW-3.4** Not id's: the mock engine's profiles (BUILTIN-18) extend Quake's table only. A
  QuakeWorld progs runs QuakeWorld's table, its 83 entries and its `PF_Fixme` at #48, under any
  profile, and its gaps fail as the profile's `PF_Fixme` does (BUILTIN-1.2, BUILTIN-18.2), or
  return 0 in the compiler differential (DIFF-12.26).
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
- **QW-6.6** A pusher's think that moves the pusher pushes the others along that move: the
  origin before the think is kept, and if the think did not free the pusher and moved it by
  more than `if (l > 1.0/64)`, it goes back to that origin and `SV_Push` moves it by the
  difference. `Length` sums the squares in float and takes the root in double, stored as a
  float. The think's `time` is the server's, `pr_global_struct->time = sv.time;`.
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
`QW/server/sv_main.c`, `SV_InitLocal` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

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
- **QW-7.4** The server's settings are QuakeWorld's, with its defaults: among them
  `deathmatch` 1, `sv_aim` 2, `sv_mintic` 0.03, `sv_maxtic` 0.1, `sv_gravity` 800 and
  `sv_maxspeed` 320. Quake's `skill`, `coop` and `noexit` are not QuakeWorld's settings, and
  `cvar` of a name the server does not have returns 0 (BUILTIN-11.7). Not modelled: `qport`, which
  is random, and the system information `serverinfo` keeps.

## QW-8 Clients signing on

**Source:** `QW/server/sv_main.c`, `SV_DirectConnect`; `QW/server/sv_user.c`, `SV_Spawn_f`,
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
- **QW-8.4** The other signon commands and the rest of `ucmds` send the client what it asks for
  and run no QuakeC, and there is no `god`; a command not in the table is "Bad user command".
  The simulation leaves them out.
- **QW-8.5** Not id's: a QuakeWorld route's clients send their commands in the server frames
  qwsv read them, from the oracle's schedule of `<frame> <client> <command>` lines, so qs-sim's
  frames meet the same commands. Its clients are named `player`, `player2` and so on, as the
  oracle's.
