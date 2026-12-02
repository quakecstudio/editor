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
`PF_stof` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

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
- **QW-3.5** Not id's: the simulation's server is WinQuake's, which reads Quake's system
  globals and has no `infokey` or `multicast`, so it refuses to make a world from a QuakeWorld
  progs, with an error naming the game, until QuakeWorld's server is ported.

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
