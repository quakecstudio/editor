# Hexen II

Prefix: `H2` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what Hexen II's engine does that id's WinQuake does not, as implemented by uHexen2,
Hammer of Thyrion ([sezero/uhexen2](https://github.com/sezero/uhexen2) at commit
`cdf6788628638b30fc5be9f739df5e547b381a03`), whose `engine/hexen2/` and `engine/h2shared/` files
carry id's and Raven Software's copyright lines. Hexen II is a third game beside Quake and
QuakeWorld, never a change to Quake's: where this spec is silent, Hexen II does what WinQuake
does. Implemented by `crates/qc-progs` (`Game`), `crates/qc-edict` (`SystemDefs`), `crates/qc-vm` and `crates/qc-builtins` for L-91
([#1171](https://github.com/quakecstudio/editor/issues/1171)); the sections that follow the
program file and its system definitions are added as the port reaches them.

## H2-1 The program file and its system definitions

**Source:** `engine/h2shared/pr_edict.c`, `PR_LoadProgs`; `engine/hexen2/progdefs.h`,
`globalvars_v103_t`, `globalvars_v111_t`, `globalvars_v112_t`, `entvars_t`, `PROGS_V103_CRC`,
`PROGS_V111_CRC`, `PROGS_V112_CRC`; `common/pr_comp.h`, `PROG_VERSION_V6`, `PROG_VERSION_V7`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

Hexen II's game code is HexenC compiled to Quake's version 6 format (PROGS-3), against one of
three sets of system definitions, which the header CRC names.

### Behaviour

- **H2-1.1** The header CRC names the system definitions, and any other fails: `switch
  (progs->crc) { case PROGS_V103_CRC: def = globals_v103; progvstr = "H2/v1.03"; ... case
  PROGS_V111_CRC: def = globals_v111; progvstr = "H2/v1.11"; ... case PROGS_V112_CRC: def =
  globals_v112; progvstr = "H2MP/v1.12"; ... default: Host_Error ("Unexpected crc ( %d ) for %s",
  progs->crc, progname); }`, with `#define PROGS_V103_CRC 14046`, `#define PROGS_V111_CRC 38488`
  and `#define PROGS_V112_CRC 26905`. So Quake's 5927 (PROGS-3.2) is refused by Hexen II's
  engine, and each of Hexen II's three by Quake's.
- **H2-1.2** The header version is 6 or 7, `case PROG_VERSION_V6: ... case PROG_VERSION_V7:
  ... default: Host_Error ("%s is of unsupported version (%d, should be %d or %d)", ...)`. A
  version 7 file's header is version 6's fifteen fields, and its statements and definitions are
  32-bit with a 16-bit pad first: `typedef struct statement_v7_s { unsigned short pad; unsigned
  short op; int a, b, c; } dstatement_v7_t;` (16 bytes) and `typedef struct { unsigned short
  pad; unsigned short type; int ofs; int s_name; } ddef_v7_t;` (12 bytes), little-endian, so
  each op and each type is the high half of its record's first 32-bit word. FTEQCC writes the
  layout as version 7 with its 92-byte header and `secondaryversion` `UH27` (FTE-24.5), whose
  first fifteen fields are these; qc-progs reads it by that `secondaryversion`. Source for the
  records: `common/pr_comp.h`.
- **H2-1.3** The system globals are those of the version's `globalvars_t`, from slot 28:
  `self` to `deathmatch` as Quake's start (EDICT-2.1) less `newmis`, then `randomclass` (since
  v1.09, so not in v1.03's), `coop`, `teamplay`, `cl_playerclass` (only v1.12's), `serverflags`
  to `done_precache`, the sixteen parms with `parm3` a string after `parm16` and the other
  fifteen floats in order, `v_forward` to `msg_entity` as Quake's, then `cycle_wrapped`,
  `crouch_cnt`, `modelindex_assassin` to `modelindex_necromancer` (not in v1.12's),
  `modelindex_sheep`, `num_players`, `exp_mult`, and the functions `main`, `StartFrame`,
  `PlayerPreThink`, `PlayerPostThink`, `ClientKill`, `ClientConnect`, `PutClientInServer`,
  `ClientReEnter`, `ClientDisconnect` and `ClassChangeWeapon`. The table below gives each
  version's slots.
- **H2-1.4** The system fields are the 166 of `entvars_t`, slots 0 to 165, the same in every
  version; a mod's own fields follow from slot 166. The table below gives them.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `PROGS_UHEXEN2_SECONDARY` | `0x37324855`, `UH27` | fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, `engine/qclib/pr_comp.h`, `PROG_SECONDARYUHEXEN2` |
| `H2_PROGS_V103_CRC` | 14046 | `engine/hexen2/progdefs.h`, `PROGS_V103_CRC` |
| `H2_PROGS_V111_CRC` | 38488 | `engine/hexen2/progdefs.h`, `PROGS_V111_CRC` |
| `H2_PROGS_V112_CRC` | 26905 | `engine/hexen2/progdefs.h`, `PROGS_V112_CRC` |

| Global | v1.03 | v1.11 | v1.12 |
| --- | --- | --- | --- |
| `self` to `deathmatch` | 28 to 36 | 28 to 36 | 28 to 36 |
| `randomclass` | none | 37 | 37 |
| `coop`, `teamplay` | 37 to 38 | 38 to 39 | 38 to 39 |
| `cl_playerclass` | none | none | 40 |
| `serverflags` to `crouch_cnt` | 39 to 86 | 40 to 87 | 41 to 88 |
| `modelindex_assassin` to `modelindex_necromancer` | 87 to 90 | 88 to 91 | none |
| `modelindex_sheep` to `ClassChangeWeapon` | 91 to 103 | 92 to 104 | 89 to 101 |

`self` to `deathmatch` are `self`, `other`, `world`, `time`, `frametime`, `force_retouch`,
`mapname`, `startspot` and `deathmatch`; `serverflags` to `crouch_cnt` are `serverflags`,
`total_secrets`, `total_monsters`, `found_secrets`, `killed_monsters`, `chunk_cnt`,
`done_precache`, `parm1`, `parm2`, `parm4` to `parm16`, `parm3`, `v_forward`, `v_up`,
`v_right`, `trace_allsolid`, `trace_startsolid`, `trace_fraction`, `trace_endpos`,
`trace_plane_normal`, `trace_plane_dist`, `trace_ent`, `trace_inopen`, `trace_inwater`,
`msg_entity`, `cycle_wrapped` and `crouch_cnt`, each vector three slots.

| Fields | Slots |
| --- | --- |
| `modelindex`, `absmin`, `absmax`, `ltime`, `movetype`, `solid`, `origin`, `oldorigin`, `velocity`, `angles`, `avelocity`, `punchangle` | 0 to 27 |
| `classname`, `model`, `frame`, `skin`, `effects`, `scale`, `drawflags`, `abslight`, `mins`, `maxs`, `size`, `hull`, `touch`, `use`, `think`, `blocked`, `nextthink`, `groundentity`, `stats_restored`, `frags`, `weapon`, `weaponmodel`, `weaponframe`, `health`, `max_health`, `playerclass` | 28 to 59 |
| `bluemana`, `greenmana`, `max_mana`, `armor_amulet`, `armor_bracer`, `armor_breastplate`, `armor_helmet`, `level`, `intelligence`, `wisdom`, `dexterity`, `strength`, `experience`, `ring_flight`, `ring_water`, `ring_turning`, `ring_regeneration`, `haste_time`, `tome_time`, `puzzle_inv1` to `puzzle_inv8`, `experience_value`, `items`, `takedamage`, `chain`, `deadflag` | 60 to 91 |
| `view_ofs`, `button0`, `button1`, `button2`, `impulse`, `fixangle`, `v_angle`, `idealpitch`, `idealroll`, `hoverz`, `netname`, `enemy`, `flags`, `flags2`, `artifact_flags`, `colormap`, `team`, `light_level`, `teleport_time`, `armortype`, `armorvalue`, `waterlevel`, `watertype`, `friction`, `ideal_yaw`, `yaw_speed`, `goalentity`, `spawnflags`, `target`, `targetname`, `dmg_take`, `dmg_save`, `dmg_inflictor`, `owner`, `movedir` | 92 to 132 |
| `message`, `soundtype`, `noise`, `noise1` to `noise3`, `rings`, `rings_active`, `rings_low`, `artifacts`, `artifact_active`, `artifact_low`, `hasted`, `inventory`, `cnt_torch`, `cnt_h_boost`, `cnt_sh_boost`, `cnt_mana_boost`, `cnt_teleport`, `cnt_tome`, `cnt_summon`, `cnt_invisibility`, `cnt_glyph`, `cnt_haste`, `cnt_blast`, `cnt_polymorph`, `cnt_flight`, `cnt_cubeofforce`, `cnt_invincibility`, `cameramode`, `movechain`, `chainmoved`, `string_index` | 133 to 165 |

Each field takes one slot in that order, a vector three (`absmin`, `absmax`, `origin`,
`oldorigin`, `velocity`, `angles`, `avelocity`, `punchangle`, `mins`, `maxs`, `size`,
`view_ofs`, `v_angle`, `movedir`).

### Test vectors

Hexen II 1.11's `data1/PROGS.DAT` and `data1/PROGS2.DAT` (GOG), read on 2026-12-09: header
version 6, CRC 38488, 392 entity fields; their global definitions put `self` at 28,
`randomclass` at 37, `modelindex_assassin` at 88 and `ClassChangeWeapon` at 104, and their field
definitions `playerclass` at 59, `movedir` at 130 and `string_index` at 165, every system name
at the slot the tables above give. The files are game data and are not in the repository;
`cargo xtask hexen2 <data1>` checks them on a local install.

Our compiler, given each version's definitions in order on FTEQCC's Hexen II target
(FTE-24.6), writes 14046, 38488 and 26905: HCC's `PR_WriteProgdefs` text (`utils/hcc/hcc.c`)
of each table's names, types and order has those CRCs.

## H2-2 The server's limits and settings

**Source:** `engine/hexen2/quakedef.h`, `MAX_EDICTS`, `MAX_CLIENTS`; `engine/h2shared/pr_edict.c`,
`ED_Alloc`, `PR_GetProgFilename`, `max_temp_edicts`; `engine/h2shared/progs.h`,
`USE_MULTIPLE_PROGS`; `engine/h2shared/pr_cmds.c`, `pr_builtin`, `pr_numbuiltins`;
`engine/hexen2/host.c`, `Host_InitLocal`'s settings; `engine/hexen2/sv_main.c`,
`SV_SpawnServer` (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

### Behaviour

- **H2-2.1** The edict array holds `#define MAX_EDICTS 600` edicts, as Quake's (LIMIT-6), and
  `ED_Alloc` with none free fails as Quake's does (EDICT-6.2): `if (i == MAX_EDICTS) {
  SV_Edicts("edicts.txt"); Host_Error ("%s: no free edicts", __thisfunc__); }`, the
  `edicts.txt` dump a debugging aid we do not write. Its search for a free edict starts after
  the client slots and `max_temp_edicts`' (`"30"`) temporary edicts: `for (i = SV_MAXCLIENTS +
  1 + max_temp_edicts.integer; i < sv.num_edicts; i++)`, which `SV_SpawnServer` makes the first
  `sv.num_edicts = svs.maxclients + 1 + max_temp_edicts.integer;`.
- **H2-2.2** A server has at most `#define MAX_CLIENTS 16` client slots, as Quake's
  (EDICT-5.1), `maxclients` of them after the world.
- **H2-2.3** The builtin table has 114 entries: `PF_Fixme` at 0, the builtins 1 to 106 ending
  with `PF_StopSound`, and seven more `PF_Fixme` (`#ifdef QUAKE2 ... #else PF_Fixme, ...
  #endif`), `const int pr_numbuiltins = Q_COUNTOF(pr_builtin);`, so a builtin number must be
  below 114.
- **H2-2.4** The server loads `progs.dat` (`static const char def_progname[] = "progs.dat";`)
  unless `maplist.txt`, from a search path no lower than `progs.dat`'s, names another for the
  map: its first line is a count, and each line after is a map name, spaces, and a program
  file, the first whose map name is the server's, compared without case, giving its file
  (`USE_MULTIPLE_PROGS`, "The boss levels used this trick in original Hexen II").
- **H2-2.5** The settings a progs reads by `cvar` include Quake's `skill` (`"1"`),
  `deathmatch`, `coop` and `teamplay` (`"0"`), and `randomclass` (`"0"`): `cvar_t randomclass
  = {"randomclass", "0", CVAR_NONE};`.

## H2-3 The VM

**Source:** `engine/h2shared/pr_exec.c`, `PR_ExecuteProgram`, `EnterFunction`, `pr_opnames`,
`MAX_STACK_DEPTH`; `common/pr_comp.h`, the `OP_` enum; `engine/hexen2/quakedef.h`,
`HX_FRAME_TIME` (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

Hexen II's VM is id's (VM-1 to VM-19) with 39 more opcodes, a deeper call stack, its own
`STATE` and arguments passed in a `CALL`'s operands. In what follows a, b and c are the
statement's operands as in `vm.md`, `OFS_PARM0` is slot 4 and `OFS_PARM1` slot 7.

### Behaviour

- **H2-3.1** Opcodes 66 to 104 are Hexen II's, in `common/pr_comp.h`'s order: `OP_MULSTORE_F`,
  `OP_MULSTORE_V`, `OP_MULSTOREP_F`, `OP_MULSTOREP_V`, `OP_DIVSTORE_F`, `OP_DIVSTOREP_F`,
  `OP_ADDSTORE_F`, `OP_ADDSTORE_V`, `OP_ADDSTOREP_F`, `OP_ADDSTOREP_V`, `OP_SUBSTORE_F`,
  `OP_SUBSTORE_V`, `OP_SUBSTOREP_F`, `OP_SUBSTOREP_V`, `OP_FETCH_GBL_F`, `OP_FETCH_GBL_V`,
  `OP_FETCH_GBL_S`, `OP_FETCH_GBL_E`, `OP_FETCH_GBL_FNC`, `OP_CSTATE`, `OP_CWSTATE`,
  `OP_THINKTIME`, `OP_BITSET`, `OP_BITSETP`, `OP_BITCLR`, `OP_BITCLRP`, `OP_RAND0`, `OP_RAND1`,
  `OP_RAND2`, `OP_RANDV0`, `OP_RANDV1`, `OP_RANDV2`, `OP_SWITCH_F`, `OP_SWITCH_V`,
  `OP_SWITCH_S`, `OP_SWITCH_E`, `OP_SWITCH_FNC`, `OP_CASE`, `OP_CASERANGE`. FTEQCC numbers
  them the same. An opcode above 104 fails as VM-3.4's does (`default: ... PR_RunError("Bad
  opcode %i", st->op);`); a Quake or QuakeWorld program still fails above 65.
- **H2-3.2** The call stack is 64 deep (`#define MAX_STACK_DEPTH 64 /* was 32 */`), entering a
  function failing with `stack overflow` when the depth reaches it, as VM-15.1. A run fails
  with `runaway loop error` at its 100001st statement (`if (++profile > 100000)`), one later
  than id's (LIMIT-4.1). Two messages differ from id's: a builtin number not below the table's
  prints it, `PR_RunError("Bad builtin call number %d", i)` with `i = -newf->first_statement`,
  and a full local stack names `EnterFunction`, `PR_RunError ("%s: locals stack overflow",
  __thisfunc__)`.
- **H2-3.3** `CALL1` to `CALL8` pass their first two arguments in operands b and c, before
  anything else the call does, even for a null function: `case OP_CALL2: ... VectorCopy(c->vector,
  G_VECTOR(OFS_PARM1)); case OP_CALL1: VectorCopy(b->vector, G_VECTOR(OFS_PARM0)); case
  OP_CALL0: ...`, falling through from `OP_CALL8`. So `CALL2` and above copy c's three slots to
  `OFS_PARM1` and then b's to `OFS_PARM0`, `CALL1` only b's, `CALL0` nothing; each copy goes
  slot by slot, x first. The rest of the call is VM-14's.
- **H2-3.4** `STATE` sets `self`'s `nextthink` to `(float)((double)time + 0.05)`
  (`HX_FRAME_TIME`), then its `frame` to a whatever `frame` holds, then its `think` to b:
  `ed->v.nextthink = *sv_globals.time + HX_FRAME_TIME; ed->v.frame = a->_float; ed->v.think =
  b->function;`. Unlike VM-17.2 it writes the frame even when it is equal.
- **H2-3.5** `OP_CSTATE` and `OP_CWSTATE` step `self`'s `frame` and `weaponframe` respectively.
  Each sets `nextthink` as H2-3.4 does, `think` to the running function's index (`ed->v.think
  = pr_xfunction - pr_functions;`) and the global `cycle_wrapped` to 0.0, then reads a and b as
  ints, `startFrame = (int)a->_float; endFrame = (int)b->_float;` (VM-9.1's conversion). With
  `startFrame <= endFrame` it counts up: a frame below `startFrame` or above `endFrame` becomes
  `startFrame`; otherwise it adds 1.0 and, past `endFrame`, sets `cycle_wrapped` to 1.0 and
  becomes `startFrame`. Otherwise it counts down the same way: a frame above `startFrame` or
  below `endFrame` becomes `startFrame`; otherwise it subtracts 1.0 and, below `endFrame`, wraps
  to `startFrame`. Each comparison is the float frame against the int converted to float, so a
  NaN frame steps to NaN. A `self` that names no edict is undefined in the C (`PROG_TO_EDICT`
  unchecked); this spec fails it as VM-17.4 does.
- **H2-3.6** `OP_THINKTIME` sets entity a's `nextthink` to `time + b`, a float sum: `ed->v.nextthink
  = *sv_globals.time + b->_float;`. On the world while the server is active it fails with
  `assignment to world entity`, as `ADDRESS` does (VM-12.2). An a that names no edict is
  undefined in the C; this spec fails it.
- **H2-3.7** The `RAND` opcodes write `OFS_RETURN` from the engine's `rand()`, each draw scaled to
  a double from 0 to 1 by `rand() * (1.0 / RAND_MAX)`. `OP_RAND0` writes the draw, `OP_RAND1`
  the draw times a, and `OP_RAND2` `a + draw * (b - a)` when `a < b`, else `b + draw * (a - b)`,
  the difference a float and the rest doubles, each result rounded to a float. `OP_RANDV0`,
  `OP_RANDV1` and `OP_RANDV2` do the same for each component of a vector, x first, one draw per
  component, each component of a and b read after the one before it is written. `RAND_MAX` is
  the C library's; this spec takes `H2_RAND_MAX`, the 15-bit draw the mock engine makes
  (DIFF-6.2), as the C library Raven built Hexen II with has. A host with no `rand()` fails the
  opcode.
- **H2-3.8** The stores write their result back to b, or through the pointer in b as
  `STOREP` does (VM-12.4, VM-12.5), and the pointer forms to c too:
  - `MULSTORE_F`, `DIVSTORE_F`, `ADDSTORE_F`, `SUBSTORE_F`: `b = b * a`, `b / a`, `b + a`,
    `b - a`, on floats.
  - `MULSTORE_V`: `b[i] *= a` for each component of b in turn, a read again each time.
  - `ADDSTORE_V`, `SUBSTORE_V`: `b[i] = b[i] + a[i]` or `b[i] - a[i]`, component by component.
  - `MULSTOREP_F`, `DIVSTOREP_F`, `ADDSTOREP_F`, `SUBSTOREP_F`: `c = (*b = *b op a)`.
  - `ADDSTOREP_V`, `SUBSTOREP_V`: `c[i] = (*b[i] = *b[i] op a[i])`, component by component.
  - `MULSTOREP_V` multiplies each of the three field slots by a but writes every result to c's
    x: `c->vector[0] = (ptr->vector[0] *= a->_float); c->vector[0] = (ptr->vector[1] *=
    a->_float); c->vector[0] = (ptr->vector[2] *= a->_float);`, so c's x ends as the z result
    and its y and z are not written.
  - `BITSET` and `BITCLR`: `b = (int)b | (int)a` and `b = (int)b & ~((int)a)`, back to a
    float; `BITSETP` and `BITCLRP` the same on the field the pointer in b names, with nothing
    written to c.
- **H2-3.9** `OP_FETCH_GBL_F`, `_S`, `_E` and `_FNC` copy element `(int)b` of the global array at
  a to c, and `OP_FETCH_GBL_V` the three slots of vector element `(int)b`, at `a + 3 * (int)b`.
  The array's last index is the int in the slot before it: `if (i < 0 || i > G_INT(st->a - 1))
  PR_RunError("array index out of bounds: %d", i);`.
- **H2-3.10** A run's switch starts unset; it is a local of `PR_ExecuteProgram`, so a nested run
  (VM-18) has its own (`int case_type = -1; float switch_float = 0;`). `OP_SWITCH_F` sets it to
  a's float and jumps by b, as `IF` does (VM-13). `OP_SWITCH_V`, `_S`, `_E` and `_FNC` fail with
  `<name> not done yet!`, the name from `pr_opnames` such as `OP_SWITCH_V`, so they never set
  it. `OP_CASE` jumps by b when the switched float equals a, an exact float comparison, and
  `OP_CASERANGE` by c when it is from a to b, inclusive. With the switch unset `OP_CASE` fails
  with `fucked case!` and `OP_CASERANGE` with `caserange fucked!`; uHexen2's `OP_CASE for %s
  not done yet!` cannot be reached, since only `OP_SWITCH_F` sets the switch.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `H2_LIMIT_MAX_STACK_DEPTH` | 64 | `pr_exec.c`, `MAX_STACK_DEPTH` |
| `H2_LIMIT_RUNAWAY` | 100001 | `pr_exec.c`, `++profile > 100000`, in LIMIT-4.1's terms |
| `H2_FRAME_TIME` | 0.05, a double | `quakedef.h`, `HX_FRAME_TIME` |
| `H2_RAND_MAX` | 0x7fff | the mock engine's draw (DIFF-6.2) |

### Test vectors

`crates/qc-vm/src/tests/hexen2.rs` runs each opcode on a hand-built Hexen II 1.11 program, with
its system globals and fields where H2-1 puts them.

## H2-4 The builtins

**Source:** `engine/h2shared/pr_cmds.c`, `pr_builtin` and the `PF_` functions it names;
`engine/h2shared/mathlib.h`, `DotProductDBL`, `VectorLengthDBL`, `M_PI`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`), against id's
`WinQuake/pr_cmds.c` at the commit in `builtins.md`.

### Behaviour

- **H2-4.1** Hexen II's table (H2-2.3) keeps id's builtin at 1 to 4, 6 to 32, 34 to 41, 43 to
  49, 51 to 59, 67 to 70, 72 to 74, 77 and 78, under id's name (`SV_MoveToGoal` at 67), and
  has its own at 5 (`lightstylestatic`), 33 (`tracearea`), 42 (`particle2`), 50 (`vhlen`), 60
  (`dprintf`), 61 (`Cos`), 62 (`Sin`), 63 (`AdvanceFrame`), 64 (`dprintv`), 65
  (`RewindFrame`), 66 (`setclass`), 71 (`lightstylevalue`), 75 and 76 (`precache_model2`,
  `precache_sound2`), and 79 to 106 (`plaque_draw`, `rain_go`, `particleexplosion`,
  `movestep`, `advanceweaponframe`, `sqrt`, `particle3`, `particle4`, `setpuzzlemodel`,
  `starteffect`, `endeffect`, `precache_puzzle_model`, `concatv`, `GetString`, `SpawnTemp`,
  `v_factor`, `v_factorrange`, `precache_sound3`, `precache_model3`, `precache_file`,
  `matchAngleToSlope`, `updateInfoPlaque`, `precache_sound4`, `precache_model4`,
  `precache_file`, `doWhiteFlash`, `UpdateSoundPos`, `StopSound`); 0, 39 and 107 to 113 are
  `PF_Fixme`. Of the builtins id's table also has, 26 have id's body word for word
  (`setorigin`, `vectoyaw`, `Spawn`, `bprint`, `dprint`, `coredump`, `traceon`, `traceoff`,
  `eprint`, `floor`, `ceil`, `checkbottom`, `pointcontents`, `fabs`, `nextent`, `particle`,
  `vectoangles`, the eight `Write` builtins and `precache_file`); each other is id's where
  this spec does not say otherwise.
- **H2-4.2** The math builtins round as uHexen2 writes them, `float` operations in floats and a
  `double` making the expression double, each result rounded to a float:
  - `random` (7) is `rand() * (1.0 / RAND_MAX)`, with `RAND_MAX` the `H2_RAND_MAX` of H2-3.7,
    where id's is `(rand() & 0x7fff) / ((float)0x7fff)`; the two give the same float for every
    draw from 0 to `H2_RAND_MAX`, so Hexen II's `random` is id's (BUILTIN-6.6).
  - `normalize` (9) and `vlen` (12) take the length in doubles, `VectorLengthDBL`, "so that 64
    bit/sse2 builds' precision matches that of x87": each component made a double before it
    is squared; `normalize` gives 0 for a zero length and otherwise multiplies each component
    by the double `1 / length`.
  - `rint` (36) adds or subtracts the double 0.1, not 0.5, before truncating: `(f > 0) ?
    (int)(f + 0.1) : (int)(f - 0.1)`, so 2.5 is 2 and 2.95 is 3.
  - `vhlen` (50) is the length of x and y, `sqrt((double)x * x + (double)y * y)`.
  - `Cos` (61) and `Sin` (62) take degrees: `angle = angle * M_PI * 2 / 360;` stored in a
    float, then the double `cos` or `sin` of it.
  - `sqrt` (84) is the double square root of its float.
  - `concatv(v, range)` (91) holds each component of v between `-range` and `range`, testing
    the low bound first.
  - `v_factor(f)` (94) is `v_right * f_x + v_forward * f_y + v_up * f_z`, each component a
    float sum from the left.
  - `v_factorrange(min, max)` (95) draws a factor component by component, x first,
    `(max - min) * num + min` in floats with `num` a `random` draw rounded to a float, and
    returns `v_factor` of it.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `H2_RINT_BIAS` | 0.1, a double | `pr_cmds.c`, `PF_rint` |
