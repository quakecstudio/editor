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
