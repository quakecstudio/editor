# Hexen II

Prefix: `H2` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what Hexen II's engine does that id's WinQuake does not, as implemented by uHexen2,
Hammer of Thyrion ([sezero/uhexen2](https://github.com/sezero/uhexen2) at commit
`cdf6788628638b30fc5be9f739df5e547b381a03`), whose `engine/hexen2/` and `engine/h2shared/` files
carry id's and Raven Software's copyright lines. Hexen II is a third game beside Quake and
QuakeWorld, never a change to Quake's: where this spec is silent, Hexen II does what WinQuake
does. Implemented by `crates/qc-progs` (`Game`), `crates/qc-edict` (`SystemDefs`), `crates/qc-vm`, `crates/qc-builtins`, `crates/qs-vfs` (`Vfs::hexen2`), `crates/qs-install` (`Title::Hexen2`) and `crates/qs-bsp` (`BspFormat::Hexen2`) for L-91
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
  (progs->crc) { ... case PROGS_V103_CRC: def = globals_v103; progvstr = "H2/v1.03"; ... case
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
- **H2-1.3** The system globals are those of the version's `globalvars_t`, from slot 28, in order:
  - `self` to `deathmatch` as Quake's start (EDICT-2.1), without `newmis`;
  - `randomclass` (since v1.09, so not in v1.03's);
  - `coop` and `teamplay`;
  - `cl_playerclass` (only v1.12's);
  - `serverflags` to `done_precache`;
  - the sixteen parms, with `parm3` a string after `parm16` and the other fifteen floats in order;
  - `v_forward` to `msg_entity` as Quake's;
  - `cycle_wrapped` and `crouch_cnt`;
  - `modelindex_assassin` to `modelindex_necromancer` (not in v1.12's);
  - `modelindex_sheep`, `num_players` and `exp_mult`;
  - the functions `main`, `StartFrame`, `PlayerPreThink`, `PlayerPostThink`, `ClientKill`,
    `ClientConnect`, `PutClientInServer`, `ClientReEnter`, `ClientDisconnect` and
    `ClassChangeWeapon`.

  The table below gives each version's slots.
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

Two ranges are shortened in the table:

- `self` to `deathmatch` are `self`, `other`, `world`, `time`, `frametime`, `force_retouch`,
  `mapname`, `startspot` and `deathmatch`.
- `serverflags` to `crouch_cnt` are `serverflags`, `total_secrets`, `total_monsters`,
  `found_secrets`, `killed_monsters`, `chunk_cnt`, `done_precache`, `parm1`, `parm2`, `parm4` to
  `parm16`, `parm3`, `v_forward`, `v_up`, `v_right`, `trace_allsolid`, `trace_startsolid`,
  `trace_fraction`, `trace_endpos`, `trace_plane_normal`, `trace_plane_dist`, `trace_ent`,
  `trace_inopen`, `trace_inwater`, `msg_entity`, `cycle_wrapped` and `crouch_cnt`. Each vector takes
  three slots.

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

Hexen II 1.11's `data1/PROGS.DAT` and `data1/PROGS2.DAT` (GOG) were read on 2026-12-09. They have
header version 6, CRC 38488 and 392 entity fields. Every system name is at the slot the tables above
give:

- Their global definitions put `self` at 28, `randomclass` at 37, `modelindex_assassin` at 88 and
  `ClassChangeWeapon` at 104.
- Their field definitions put `playerclass` at 59, `movedir` at 130 and `string_index` at 165.

The files are game data and are not in the repository; `cargo xtask hexen2 <data1>` checks them on a
local install.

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
- **H2-2.4** The server loads `progs.dat` (`static const char def_progname[] = "progs.dat";`) unless
  `maplist.txt` names another program for the map. `maplist.txt` is read only from a search path no
  lower than `progs.dat`'s. Its first line is a count. Each line after is a map name, spaces and a
  program file. The first line whose map name is the server's, compared without case, gives the file
  (`USE_MULTIPLE_PROGS`, "The boss levels used this trick in original Hexen II"). The list is read
  with `FS_fgets (build, sizeof(build), &FH)` into `char build[256]`, so a line longer than 255
  bytes is read as two. The count is `atoi(build)`. The list names nothing in either case:
  - the count is 0 or less (`if (entries <= 0)`);
  - a line is missing before the count is read.

  Each entry is read in this order:
  - It is cut at its first `'\r'` or `'\n'`.
  - Its tabs become spaces.
  - Its trailing spaces are dropped, down to but not including its first byte (`while (--test >
    &build[0])`).
  - It is split at its first space, `strchr(build, ' ')`. An entry with no space is passed over.

  The file is the rest after the spaces, `q_strlcpy(finalprogname, test, sizeof(finalprogname))`
  into `finalprogname[MAX_QPATH]`, so at most 63 bytes. A `maplist.txt` whose game directory's
  `path_id` is below `progs.dat`'s is ignored, `"ignored %s from a gamedir with lower priority\n"`.
- **H2-2.5** The settings a progs reads by `cvar` include Quake's `skill` (`"1"`),
  `deathmatch`, `coop` and `teamplay` (`"0"`), and `randomclass` (`"0"`): `cvar_t randomclass
  = {"randomclass", "0", CVAR_NONE};`. `engine/h2shared/quakefs.c` adds `cvar_t oem = {"oem",
  "0", CVAR_ROM};` and `cvar_t registered = {"registered", "0", CVAR_ROM};`, which it sets to
  `"1"` when it finds the registered or the Matrox OEM copy's paks; both start at `"0"`.
  `engine/hexen2/sv_main.c` adds the effect settings `cvar_t sv_ce_scale = {"sv_ce_scale",
  "0", CVAR_ARCHIVE};` and `cvar_t sv_ce_max_size = {"sv_ce_max_size", "0", CVAR_ARCHIVE};`
  (H2-7.3).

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
  anything else the call does, even for a null function: `case OP_CALL2: vecptr =
  G_VECTOR(OFS_PARM1); VectorCopy(c->vector, vecptr); case OP_CALL1: vecptr = G_VECTOR(OFS_PARM0);
  VectorCopy(b->vector, vecptr); case OP_CALL0: ...`, falling through from `OP_CALL8`. So `CALL2` and above copy c's three slots to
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
  The array's last index is the int in the slot before it: `if (i < 0 || i > G_INT(st->a - 1)) { ...
  PR_RunError("array index out of bounds: %d", i);`.
- **H2-3.10** A run's switch starts unset; it is a local of `PR_ExecuteProgram`, so a nested run
  (VM-18) has its own (`int case_type = -1; float switch_float = 0;`). `OP_SWITCH_F` sets it to
  a's float and jumps by b, as `IF` does (VM-13). `OP_SWITCH_V`, `_S`, `_E` and `_FNC` fail with
  `<name> not done yet!`, the name from `pr_opnames` such as `OP_SWITCH_V`, so they never set
  it. `OP_CASE` jumps by b when the switched float equals a, an exact float comparison, and
  `OP_CASERANGE` by c when it is from a to b, inclusive. With the switch unset `OP_CASE` fails
  with `fucked case!` and `OP_CASERANGE` with `caserange fucked!`; uHexen2's `OP_CASE for %s
  not done yet!` cannot be reached, since only `OP_SWITCH_F` sets the switch.

- **H2-3.11** A version 6 program's operands are read zero-extended: `PR_ConvertV6Stmts`
  converts each with `v7ptr->a = (unsigned short)LittleShort(v6ptr->a);`, and so b and c,
  "if we sign-extend them, most of the code will not work - we will have negative array
  offsets in PR_ExecuteProgram()". Hexen II 1.11's `PROGS.DAT` has 49,080 globals, so its
  operands reach past slot 32767, which Quake's VM, reading them signed, cannot (VM-1.4). A
  jump's offset is sign-extended back, `if (is_progs_v6) jump_ofs = (signed short)jump_ofs;`:
  `GOTO`'s a, `IF`'s, `IFNOT`'s, `OP_SWITCH_F`'s and `OP_CASE`'s b, and `OP_CASERANGE`'s c.
  uHexen2's version 7 programs (H2-1.2) store 32-bit operands and are read as stored.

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

- **H2-4.1** Hexen II's table (H2-2.3) has three kinds of entry:
  - It keeps id's builtin, under id's name, at 1 to 4, 6 to 32, 34 to 41, 43 to 49, 51 to 59, 67 to
    70, 72 to 74, 77 and 78 (`SV_MoveToGoal` at 67).
  - It has its own at 5 (`lightstylestatic`), 33 (`tracearea`), 42 (`particle2`), 50 (`vhlen`), 60
    (`dprintf`), 61 (`Cos`), 62 (`Sin`), 63 (`AdvanceFrame`), 64 (`dprintv`), 65 (`RewindFrame`), 66
    (`setclass`), 71 (`lightstylevalue`), 75 and 76 (`precache_model2`, `precache_sound2`), and 79
    to 106. Those last are, in order, `plaque_draw`, `rain_go`, `particleexplosion`, `movestep`,
    `advanceweaponframe`, `sqrt`, `particle3`, `particle4`, `setpuzzlemodel`, `starteffect`,
    `endeffect`, `precache_puzzle_model`, `concatv`, `GetString`, `SpawnTemp`, `v_factor`,
    `v_factorrange`, `precache_sound3`, `precache_model3`, `precache_file`, `matchAngleToSlope`,
    `updateInfoPlaque`, `precache_sound4`, `precache_model4`, `precache_file`, `doWhiteFlash`,
    `UpdateSoundPos` and `StopSound`.
  - 0, 39 and 107 to 113 are `PF_Fixme`.

  Of the builtins id's table also has, 26 have id's body word for word: `setorigin`, `vectoyaw`,
  `Spawn`, `bprint`, `dprint`, `coredump`, `traceon`, `traceoff`, `eprint`, `floor`, `ceil`,
  `checkbottom`, `pointcontents`, `fabs`, `nextent`, `particle`, `vectoangles`, the eight `Write`
  builtins and `precache_file`. The others are id's except where this spec says otherwise.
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
- **H2-4.3** `remove(e)` (15), `PF_Remove`, frees no world and no client: `if (ed ==
  sv.edicts)` and then `i = NUM_FOR_EDICT(ed); if (i <= SV_MAXCLIENTS)` each print a developer
  message ("Tried to remove the world at %s in %s!", "Tried to remove a client ...") and
  return; any other edict goes to `ED_Free` as id's does.
- **H2-4.4** `findradius(org, rad)` (22) is `PF_findradius`. It squares `rad` in a float (`rad *=
  rad;`) and tests each edict that is not free and not `SOLID_NOT`. Axis by axis, x first, it
  computes `d = org[0] - (ent->v.origin[0] + (ent->v.mins[0] + ent->v.maxs[0]) * 0.5)`, with 1 for y
  and 2 for z, in doubles
  and stores it in the float `d`. It sums `d * d` in the float `lensq`. The edict is skipped as soon
  as `lensq > rad`. There is no square root, so an edict id's `Length (eorg) > rad` would keep can
  be dropped and the other way about, and an edict with a NaN distance stays in. The chain is linked
  as id's is.
- **H2-4.5** `ftos` (26) and `vtos` (27) format as id's do but write into the next of 16 buffers:
  `pr_string_temp[(STRINGTEMP_BUFFERS-1) & ++pr_string_tempindex]`, with `STRINGTEMP_BUFFERS` 16 and
  a `byte` index. The first call writes buffer 1. A result keeps its text until the sixteenth call
  after it, where id's keeps it until the next call.
- **H2-4.6** `lightstyle(style, value)` (35), `PF_lightstyle`, reads both arguments and then
  ends the server for a style outside the array, `if (style < 0 || style >= MAX_LIGHTSTYLES)
  Host_Error("%s: style = %d", __thisfunc__, style);`, so the message is `PF_lightstyle: style
  = n`; id's does not check.
- **H2-4.7** `ChangeYaw()` (49), `PF_changeyaw`, turns `self` as id's does and returns the
  turn it wanted before `yaw_speed` limits it: `G_FLOAT(OFS_RETURN) = 0;` when the yaw already
  equals `ideal_yaw`, else `G_FLOAT(OFS_RETURN) = move;` after the wrap into -180 to 180.
- **H2-4.8** The precache builtins read as id's do, with these differences. The error outside
  the spawn functions names the function, `PR_RunError ("%s: Precache can only be done in
  spawn functions", __thisfunc__)` (`PF_precache_sound` or `PF_precache_model`), and is not
  raised while `ignore_precache` is set, which only the console's `create` command sets while it
  runs a spawn function on a new edict (`Host_Create_f`). The model list has
  `MAX_MODELS` 512 entries and the sound list `MAX_SOUNDS` 512 under the default protocol 19
  (`PROTOCOL_VERSION (PROTOCOL_RAVEN_112)`; 256 under protocol 18, chosen by `-protocol 18`).
  `precache_model2` (75), `precache_sound2` (76), `precache_sound4` (101) and
  `precache_model4` (102) return without reading their argument when `registered` is 0, and
  `precache_sound3` (96) and `precache_model3` (97) when both `registered` and `oem` are 0
  (H2-2.5); 98 and 103 are `precache_file`.
- **H2-4.9** `setmodel(e, m)` (3), `PF_setmodel`, is id's but for its message: a model not
  precached is `PR_RunError ("no precache: %s", m)`, with no newline. The model it stores is
  `PR_SetEngineString(*check)`, the precache list's string, where id's stores `m`; the two have
  the same text, and QuakeC compares strings by their text, so no program sees the difference.
- **H2-4.10** `makestatic(e)` (69), `PF_makestatic`, finds the model with `SV_ModelIndex`,
  which gives 0 for an empty name and, for a name not precached, prints "SV_ModelIndex: model
  %s not precached" and gives 0, where id's ends the program. Its `svc_spawnstatic` carries the
  model as a short and, after frame, colormap and skin, the bytes `(int)(scale*100.0)&255`,
  `drawflags` and `(int)(abslight*255.0)&255`: 18 bytes to id's 14.
- **H2-4.11** `ambientsound(pos, samp, vol, atten)` (74), `PF_ambientsound`, looks the sample
  up among the first `SV_MAXSOUNDS` entries and, under protocol 19, writes its number as a
  short: 11 bytes to id's 10.
- **H2-4.12** `sound(e, chan, samp, vol, atten)` (8), `PF_sound`, reads every argument first,
  e by `G_EDICT` and the sample by `G_STRING`, and has `SV_StartSound` check them. A sample
  equal to `misc/null.wav` ignoring case, `q_strcasecmp(sample,"misc/null.wav") == 0`, stops
  the sound instead: `SV_StopSound` drops it when `sv.datagram.cursize > MAX_DATAGRAM-4`, else
  takes `NUM_FOR_EDICT(entity)` and writes `svc_stopsound` and the channel short, 3 bytes. A
  volume outside 0 to 255, an attenuation outside 0 to 4 and a channel outside 0 to 7 end the
  server with `Host_Error` and id's texts, where id's ends the program with `Sys_Error`. The
  sound is looked up from entry 1 to `MAX_SOUNDS`; a number of 256 or more is sent as
  `SND_OVERFLOW` and the number less 256, in the same 13 bytes at most. The server's
  datagram, reliable datagram and signon buffer each hold `NET_MAXMESSAGE` (16384) bytes,
  where id's datagrams hold 1024 and its signon 8192; the tests for room in the datagram
  still subtract from `MAX_DATAGRAM`, 1024. A sample that is not precached is the console message
  `SV_StartSound: %s not precached` (BUILTIN-3.4).
- **H2-4.13** `changelevel(s1, s2)` (70), `PF_changelevel`, takes a second argument, the spot
  to start at. It marks the change issued before reading either string, and appends
  `changelevel s1 s2` and a newline when `serverflags` has `SFL_NEW_UNIT` (16) or
  `SFL_NEW_EPISODE` (32), else `changelevel2 s1 s2` and a newline.
- **H2-4.14** `aim(e, org, speed)` (44) takes the shot's origin as its second argument and
  the speed as its third, and `walkmove(yaw, dist, set_trace)` (32) a third, whether the move
  sets the trace globals. Neither extra argument changes what the mock answers, which is id's
  (`aim` a copy of `v_forward`, DIFF-7.4), so the mock runs id's builtins for both numbers;
  what each argument does in the world is the simulation's.
- **H2-4.15** `dprintf(s, f)` (60) and `dprintv(s, v)` (64) read their second argument and then
  their first as a string, and print to the developer console with the first as the format
  and the second as its one argument: `Con_DPrintf (G_STRING(OFS_PARM0),temp);`, `temp` being
  `%d` of `f` when `f == (int)f`, else `%5.1f`, and `'%5.1f %5.1f %5.1f'` of `v`. Only a bad
  string is observable; the mock keeps no console text.
- **H2-4.16** `setclass(e, class)` (66), `PF_setclass`, takes `NUM_FOR_EDICT` of e and prints
  "tried to change class of a non-client" and returns when it is not from 1 to `maxclients`.
  Otherwise it sends the client `playerclass n` and sets e's `playerclass` field to `class`:
  `e->v.playerclass = newclass;`.
- **H2-4.17** `lightstylestatic(style, value)` (5), `PF_lightstylestatic`, holds the int
  `value` from 0 to 25 (`if (value < 0) value = 0; else if (value > 'z'-'a') value =
  'z'-'a';`) and sets the style to the one letter `styleDefs[value]`, `a` to `z`, sending it
  to the clients when the server is active. uHexen2 does not check the style:
  `sv.lightstyles[styleNumber] = styleString;` writes outside the array for one outside 0 to
  63. QuakeC Studio ends the server for one instead, as `lightstyle` does (H2-4.6), with
  `PF_lightstylestatic: style = n`.
- **H2-4.18** `lightstylevalue(style)` (71) is `PF_lightstylevalue`. It returns 0 for a style
  outside 0 to 63, and otherwise `(int)((float)d_lightstylevalue[style]/22.0)`. `d_lightstylevalue`
  is the brightness the client's `R_AnimateLight` last gave the style:
  - A style of no letters is 256.
  - A style starting `1`, `2` or `3` steps through the letters after it at 10, 20 or 30 a second: `v
    = locusHz[c-'1'] % (cl_lightstyle[i].length-1); d_lightstylevalue[i] =
    (cl_lightstyle[i].map[v+1]-'a')*22;`. It is 256 when there are no letters after it.
  - Any other style steps through its letters at 10 a second: `(cl_lightstyle[i].map[v]-'a')*22`
    with `v = (int)(cl.time*10) % cl_lightstyle[i].length`.

  The client keeps a style's first 63 bytes (`q_strlcpy (cl_lightstyle[i].map, MSG_ReadString(),
  MAX_STYLESTRING);`), and a `char` is signed. The value is the client's, so it depends on when the
  client last drew; the mock takes it as `R_AnimateLight` gives it from the server's own styles at
  the server clock.
- **H2-4.19** `AdvanceFrame(start, end)` (63) is `PF_AdvanceFrame`. It steps `self`'s `frame` in
  floats:
  - A frame below `start` or above `end` becomes `start`, and the result is 0.
  - The frame `end` becomes `start`, and the result is 1.
  - Any other frame goes up by one. The result is 2 when the frame is then `end`, and 0 when it is
    not.

  With `start` above `end`, every frame but a NaN is outside, so the frame is set to `start`.
- **H2-4.20** `RewindFrame(start, end)` (65), `PF_RewindFrame`, is `AdvanceFrame` the other
  way: a frame above `start` or below `end` becomes `start`, returning 0; `end` becomes
  `start`, returning 1; any other goes down by one, returning 2 when it is then `end`, else 0.
- **H2-4.21** `advanceweaponframe(start, end)` (83) is `PF_advanceweaponframe`. It steps `self`'s
  `weaponframe` either way:
  - A frame outside the range (`(endframe > startframe && (weaponframe > endframe || weaponframe <
    startframe)) || (endframe < startframe && (weaponframe < endframe || weaponframe >
    startframe))`) becomes `start`, and the result is `WF_CYCLE_STARTED` 1.
  - The frame `end` becomes `start`, and the result is `WF_CYCLE_WRAPPED` 2.
  - Any other frame moves one toward `end`, or not at all when `start` and `end` are equal. The
    result is `WF_LAST_FRAME` 3 when the frame is then `end`, and `WF_NORMAL_ADVANCE` 0 when it is
    not.
- **H2-4.22** `makevectors(ang)` (1) is id's but for `AngleVectors` (`engine/h2shared/mathlib.c`),
  whose `right` negates each sum, `right[0] = -1 * (sr * sp * cy + cr * -sy); right[1] = -1 *
  (sr * sp * sy + cr * cy); right[2] = -1 * (sr * cp);`, where id's negates each term,
  `right[0] = (-1*sr*sp*cy+-1*cr*-sy);`. Negation is exact, so the two differ only where a sum
  is zero: Hexen II's gives -0 where id's gives +0, so zero angles make `v_right` `'-0 -1 -0'`
  where id's is `'0 -1 -0'`. The angles, sines, cosines, `forward` and `up` are id's
  (BUILTIN-6.1).
- **H2-4.23** `matchAngleToSlope(slope, actor)` (99), `PF_matchAngleToSlope`, takes
  `G_EDICT(OFS_PARM1)`, runs `AngleVectors` (H2-4.22) on its `angles` into `old_forward`,
  `old_right` and the global `v_up`, runs `vectoangles` of `slope`, leaving it in
  `OFS_RETURN`, and takes `pitch = G_FLOAT(OFS_RETURN) - 90` and the yaw `OFS_RETURN+1`. It
  then runs `AngleVectors` on `'0 yaw 0'` into a local `v_forward` and the globals `v_right`
  and `v_up`, takes `mod` 1 when `DotProduct(v_forward, old_right) < 0`, else -1, and `dot =
  DotProduct(v_forward, old_forward)`, and sets the actor's `angles[0] = dot * pitch` and
  `angles[2] = (1-fabs(dot)) * pitch * mod`, all in floats; `angles[1]` is kept.
- **H2-4.24** `updateInfoPlaque(index, mode)` (100), `PF_updateInfoPlaque`, converts both
  floats to `unsigned int` (as x86-64 does, BUILTIN-18's `float_to_unsigned`). An index below
  32 is bit `index` of `info_mask`, below 64 bit `index - 32` of `info_mask2`, and any other
  fails with `PR_RunError ("%s: bad objective index %u", __thisfunc__, idx)`. The bit is
  flipped unless `mode & 1` (`FORCE_ON`) and it is set, or `mode & 2` (`FORCE_OFF`) and it is
  clear. The `map` command clears `info_mask`, and sets `info_mask2` to `0x80000000` in
  deathmatch outside coop, else 0.
- **H2-4.25** The effect builtins write to the datagram. `particle2` (42), `particle3` (85)
  and `particle4` (86) read their arguments and write 35, 14 and 12 bytes unless the
  datagram holds more than `MAX_DATAGRAM-36`, `-15` and `-13` (`SV_StartParticle2`,
  `SV_StartParticle3`, `SV_StartParticle4`). `rain_go` (80) writes 19 bytes and
  `particleexplosion` (81) 13 with no such check. `doWhiteFlash()` (104) writes `svc_stufftext`
  and `wf\n`, 5 bytes, to the reliable datagram.
- **H2-4.26** `UpdateSoundPos(e, chan)` (105) and `StopSound(e, chan)` (106) take `G_EDICT` of
  e and end the server for a channel outside 0 to 7, `Host_Error ("%s: channel = %i",
  __thisfunc__, channel)`. `SV_UpdateSoundPos` and `SV_StopSound` then drop the message when
  the datagram holds more than `MAX_DATAGRAM-4`, else take `NUM_FOR_EDICT(entity)` and write
  9 and 3 bytes.
- **H2-4.27** `setpuzzlemodel(e, name)` (87) and `precache_puzzle_model(name)` (90) name the model
  `models/puzzle/<name>.mdl` (`va ("models/puzzle/%s.mdl", m)`). `setpuzzlemodel` takes `G_EDICT` of
  e, then finds the model in the precache list. A missing model is added to the list at any server
  state ("NO PRECACHE FOR PUZZLE PIECE: %s"). A full list fails with `PF_setpuzzlemodel: overflow`.
  It then sets three things on e and links it:
  - `model` is the name.
  - `modelindex` is the entry.
  - The size comes from the model's bounds, as `setmodel` does (`SetMinMaxSize`'s rotation is off,
    `rotate = false;`).

  `precache_puzzle_model` fails outside the spawn functions with `PF_precache_puzzle_model: Precache
  can only be done in spawn functions`, returns its argument, fails a name whose first byte is a
  space or below as `Bad string` (`PR_CheckEmptyString`), and adds the model to the list,
  `PF_precache_puzzle_model: overflow` when it is full. Neither checks `registered`.
- **H2-4.28** `tracearea(v1, v2, mins, maxs, nomonsters, forent)` (33), `PF_tracearea`, reads
  its four vectors, `nomonsters`, and `forent` by `G_EDICT`, then traces a box with
  `forent`'s `hull` set to 0 for the trace, `SV_Move (v1, mins, maxs, v2, nomonsters, ent)`,
  and sets the trace globals with `PR_SetTrace`, the nine id's `traceline` sets. The mock
  traces its empty world as its `traceline` does (DIFF-7.1).
- **H2-4.29** `movestep(x, y, z, set_trace)` (82), `PF_movestep`, moves `self` by the vector `'x y
  z'` with `SV_movestep (ent, v, false, true, set_trace)`, so without relinking it, and returns the
  result as an int, `G_INT(OFS_RETURN) = SV_movestep (...)`, not a float. The mock judges as its
  `walkmove` does (DIFF-7.7). When `self`'s `flags` has none of `FL_ONGROUND`, `FL_FLY` and
  `FL_SWIM`, it returns the int 0 and changes nothing. Otherwise it adds the vector to `self`'s
  `origin` in floats, makes no link and returns the int 1. `SV_movestep` moves a monster over no
  ground the same way, with `VectorAdd (ent->v.origin, move, ent->v.origin)`.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `H2_RINT_BIAS` | 0.1, a double | `pr_cmds.c`, `PF_rint` |
| `H2_STRINGTEMP_BUFFERS` | 16 | `pr_cmds.c`, `STRINGTEMP_BUFFERS` |
| `H2_MAX_MODELS` | 512 | `engine/hexen2/quakedef.h`, `MAX_MODELS` |
| `H2_MAX_SOUNDS` | 512 | `quakedef.h`, `MAX_SOUNDS_H2MP` |
| `H2_NET_MAXMESSAGE` | 16384 | `engine/hexen2/net.h`, `NET_MAXMESSAGE` |
| `H2_STYLE_LETTERS` | 25 | `pr_cmds.c`, `PF_lightstylestatic`, `'z'-'a'` |
| `H2_MAX_STYLESTRING` | 64 | `quakedef.h`, `MAX_STYLESTRING` |
| `H2_LIGHT_STEP` | 22 | `r_light.c`, `R_AnimateLight`; `pr_cmds.c`, `PF_lightstylevalue` |
| `H2_NO_STYLE` | 256 | `r_light.c`, `R_AnimateLight` |
| `H2_STYLE_RATES` | 10, 20, 30 | `r_light.c`, `R_AnimateLight`, `locusHz` |

## H2-5 Temporary edicts

**Source:** `engine/h2shared/pr_edict.c`, `ED_Alloc_Temp`, `ED_Free`, `ED_ClearEdict`,
`max_temp_edicts`; `engine/h2shared/progs.h`, `edict_t`; `engine/hexen2/sv_main.c`,
`SV_SpawnServer`; `engine/hexen2/host.c`, `SV_DropClient`;
`engine/h2shared/pr_cmds.c`, `PF_SpawnTemp` (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

### Behaviour

- **H2-5.1** The `max_temp_edicts` edicts after the client slots, 30 by default (`cvar_t
  max_temp_edicts = {"max_temp_edicts", "30", CVAR_ARCHIVE};`), are temporary edicts. A new
  map's server clears each, marks it free and gives it a `freetime` of -999: `ED_ClearEdict(ent);
  ent->free = true; ent->freetime = -999;`. `num_edicts` starts past them (H2-2.1), and
  `spawn` and the map's entities never take one.
- **H2-5.2** `ED_Alloc_Temp` scans the temporary edicts in order and takes the first that is
  free with `e->freetime < 2 || sv.time - e->freetime > 0.5`, as `ED_Alloc` judges (EDICT-6.3).
  With none, it takes the one whose `alloctime` is least, the first of equals (`if (Least ==
  NULL || e->alloctime < Least->alloctime)`), freeing it first, `ED_Free(Least);`, whether it
  was in use or not. The edict taken is cleared, and its `alloctime`, a `float` in `edict_t`,
  set to `sv.time`. `ED_Free` also sets `ed->alloctime = -1;`.
- **H2-5.3** `SpawnTemp()` (93) returns the edict `ED_Alloc_Temp` takes.
- **H2-5.4** `ED_ClearEdict` clears the edict's baseline with its fields, `memset
  (&e->baseline, 0, sizeof(e->baseline));` (`#ifndef H2W`), so each edict `ED_Alloc` or
  `ED_Alloc_Temp` takes, and each temporary edict a new map clears, has a baseline of zeros,
  its `ClearCount` included (H2-13.11). `SV_DropClient` runs it on the client's edict
  (`ED_ClearEdict(host_client->edict);`), where Quake's leaves the body. The store counts the
  clearings of each edict, and the server keeps with each baseline the count it was made at:
  a baseline whose edict has been cleared since is all zeros.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `H2_MAX_TEMP_EDICTS` | 30 | `pr_edict.c`, `max_temp_edicts` |
| `H2_TEMP_EDICT_FREETIME` | -999 | `sv_main.c`, `SV_SpawnServer` |
| `H2_FREED_ALLOCTIME` | -1 | `pr_edict.c`, `ED_Free` |

## H2-6 The strings file

**Source:** `engine/h2shared/host_string.c`, `Host_LoadStrings`, `Host_GetString`;
`engine/hexen2/sv_main.c`, `SV_SpawnServer`; `engine/h2shared/quakefs.c`, `FS_LoadFile`;
`engine/h2shared/pr_cmds.c`, `PF_plaque_draw`, `PF_GetString`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

### Behaviour

- **H2-6.1** Each new map's server loads `strings.txt` from the game's search path after the
  progs, `Host_LoadStrings();`. A missing file ends the server, `Host_Error ("%s: couldn't
  load strings.txt", __thisfunc__)`, and so does one with no line,
  `Host_LoadStrings: no string lines found`.
- **H2-6.2** The file is read with a zero after it, so its text ends at its first zero byte.
  The first `\r` or `\n` in it is the newline, and each newline ends a line; a file with
  none has no line. The other of the two, wherever it is, moves the next line's start on by
  one (`else { start++; }`), so a `\r\n` file's lines skip the `\n`. Every `\r` and `\n`
  becomes a zero, so a line is the text from its start to the next `\r`, `\n` or the end.
  Text after the last newline is no line. `host_string_count` is the number of lines.
- **H2-6.3** `GetString(n)` (92) fails for `n` below 1 or above the count and `plaque_draw(to,
  n)` (79) for `n` below 0 or above it ("0 means \"clear the plaquemessage\""), each with
  `PR_RunError ("%s: unexpected index %d (host_string_count: %d)", __thisfunc__, idx,
  host_string_count)`, `n` the float argument truncated. `GetString` returns line `n - 1` as
  an engine string, the same value on every call; `plaque_draw` checks the index before it
  reads `to`, then writes `svc_plaque` and the index as a short, 3 bytes, to `to`.

## H2-7 Client effects

**Source:** `engine/hexen2/sv_effect.c`, `SV_ClearEffects`, `SV_ParseEffect`, `SV_SendEffect`;
`engine/hexen2/effects.h`, `MAX_EFFECTS`, the `CE_` numbers, `struct EffectT`;
`engine/h2shared/pr_cmds.c`, `PF_starteffect`, `PF_endeffect`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

### Behaviour

- **H2-7.1** The server keeps `MAX_EFFECTS` (256) effect slots, `sv.Effects`, each an `int`
  type, 0 when free, and a `float` `expire_time`, 0 for none; a new map clears them all.
- **H2-7.2** `starteffect(type, ...)` (88) runs `SV_ParseEffect`. The type is the first argument as
  a `byte` (`byte effect; effect = G_FLOAT(OFS_PARM0);`, the low byte of the int conversion on x86).
  It takes the first slot that is free or whose `expire_time` is set and not after `sv.time`
  (`!sv.Effects[idx].type || (sv.Effects[idx].expire_time && sv.Effects[idx].expire_time <=
  sv.time)`), failing with `MAX_EFFECTS reached` when none is. It clears the slot, sets its type,
  returns the slot's number as a float, and reads the type's arguments. `expire_time` depends on the
  kind:
  - `sv.time + 1` for the smoke kinds (4, 20 to 23, 26, 27, 35, 37, 42, 46, 59, 60, 62), for the
    explosion, spark and flash kinds (5 to 17 but 18, 19, 24, 25, 28 to 34, 36, 45, 47 to 54, 56 to
    58, 61), and for `CE_TELEPORTERPUFFS` (38) and `CE_TELEPORTERBODY` (39).
  - `sv.time + 10` for `CE_BONESHARD` (40) and `CE_BONESHRAPNEL` (41).
  - `sv.time + 3` for `CE_CHUNK` (55).
  - 0, unchanged, for `CE_RAIN` (1), `CE_FOUNTAIN` (2), `CE_QUAKE` (3), `CE_RIDER_DEATH` (18),
    `CE_SNOW` (43) and `CE_GRAVITYWELL` (44).

  Any other type fails with `SV_ParseEffect: bad type` after the slot has taken it and the return is
  written, so the slot stays taken. The slot keeps its type's arguments, read from `OFS_PARM1` on. A
  vector is kept as it is. A float stored in an `int` or `unsigned char` field is converted as C
  converts it. Some kinds differ:
  - The smoke kinds 4, 20 to 23, 26, 27, 35 and 37 take the frame length from the third argument and
    frame 0.
  - The mission pack's 42, 46, 59, 60 and 62 take the frame length 0.05 and the frame from the third
    argument.
  - A bone missile's angular velocity is its velocity's argument, `VectorCopy(G_VECTOR(OFS_PARM2),
    sv.Effects[idx].ef.Missile.avelocity)`.
- **H2-7.3** `SV_SendEffect` then writes to the reliable datagram, under protocol 19:
  `svc_start_effect`, the slot, the type and the type's fields. The sizes are:
  - 35 bytes for rain, 23 for snow, 21 for a fountain and 13 for a quake;
  - 29 for smoke (the frame float is sent above protocol 18, `if (sv_protocol >
    PROTOCOL_RAVEN_111)`);
  - 9 for an explosion, a spark, a flash, the rider's death or the teleporter's puffs;
  - 15 for a gravity well, 25 for a teleporter body, 45 for a bone missile and 17 for a chunk.

  With `sv_ce_scale` above 0 every type but rain, snow, a fountain, a rider death and a gravity well
  goes instead to the datagram of each active client within the type's distance times the scale
  (H2-13.17).
- **H2-7.4** `endeffect(e, slot)` (89) reads both arguments and uses the second, truncated:
  `idx = G_FLOAT(OFS_PARM0); idx = G_FLOAT(OFS_PARM1);`. A free slot is left alone; a taken
  one is freed and `svc_end_effect` and the slot, 2 bytes, go to the reliable datagram.
  uHexen2 does not check the slot (`if (!sv.Effects[idx].type)` reads outside the array for
  one outside 0 to 255); QuakeC Studio takes such a slot as free.

## H2-8 The search path

**Source:** `engine/h2shared/quakefs.c`, `FS_Init`, `FS_AddGameDirectory`, `FS_LoadPackFile`,
`check_known_paks`, `CheckRegistered`, `FS_Gamedir`, `FS_OpenFile`, the `pakdata`,
`demo_pakdata`, `oem0_pakdata` and `old_pakdata` tables; `engine/h2shared/quakefs.h`, the
`GAME_` flags; `engine/h2shared/hashindex.c`, `Hash_Add`; `engine/h2shared/hashindex.h`,
`Hash_First`; `common/pakfile.h`, `MAX_FILES_IN_PACK`; `engine/h2shared/h2config.h`,
`ENABLE_OLD_RETAIL` and `ENABLE_OLD_DEMO`, both 0
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`). The `hexen2` build defines
neither `H2MP` nor `H2W`.

### Behaviour

- **H2-8.1** The base directory is the value after the first `-basedir`, or the host's own
  when `-basedir` is absent or ends the arguments; an empty value fails with `Bad argument to
  -basedir`. The base game directory is `data1`, not `id1`.
- **H2-8.2** `FS_AddGameDirectory` tries `pak0.pak` to `pak9.pak` and, "unlike Quake",
  goes on past a missing one ("the mission pack has only pak3, hw has only pak4"). Each pak
  goes above the last, and then the directory itself goes above its paks, "which, in turn,
  will allow override files": a loose `progs.dat` in `data1` is read before the one in its
  paks.
- **H2-8.3** `FS_LoadPackFile` skips a file that is shorter than the pak header or does not start
  with `PACK` (`is not a packfile, ignored`). It fails with `Invalid packfile %s (dirlen: %i,
  dirofs: %i)` for a negative `dirlen` or `dirofs`, before it checks the count. It skips a pak whose
  `dirlen / sizeof(dpackfile_t)` is 0 (`has no files, ignored`) or more than `MAX_FILES_IN_PACK`
  (2048) (`has %i files (max. allowed is %i), ignored`), and fails with `Error reading %s` when the
  directory cannot be read whole. Two cases are undefined in C and fail in QuakeC Studio as PAK-2.6
  and PAK-2.9 fail:
  - a `dirlen` of 2048 entries and part of another, which `fread` writes past
    `info[MAX_FILES_IN_PACK]`;
  - an entry name with no zero in its 56 bytes, which `qerr_strlcpy` reads on past.
- **H2-8.4** Within a pak a name is matched exactly (`strcmp`), and when two entries share
  it the later one in the directory is found: `Hash_Add` puts each entry at the head of its
  chain (`hi->indexChain[index] = hi->hash[h]; hi->hash[h] = index;`) and `Hash_First`
  starts there. id's engine finds the first (PAK-2.11). A loose file is looked for under
  every name, the shareware rule of FS-3.4 having no counterpart; FS-3.7 to FS-3.9 hold as
  for Quake. QuakeC Studio has no user directory above each game directory, as uHexen2's
  Windows build has none (`DO_USERDIRS` 0), since the app's own files live where `qs-paths`
  puts them.
- **H2-8.5** Each pak of `data1` and `portals` is checked against Raven's releases by its number,
  file count and directory CRC (`check_known_paks`). A match sets one flag. In `data1`:
  - pak0 of 696 files and CRC 34289 is `GAME_REGISTERED0`;
  - pak1 of 523 and 2995 is `GAME_REGISTERED1`;
  - pak2 of 183 and 4807 is `GAME_OEM2`;
  - pak0 of 797 and 22780 is `GAME_DEMO`;
  - pak0 of 697 and 9787 is `GAME_OEM0`;
  - pak0 of 701 and 20870 is `GAME_OLD_DEMO`;
  - pak0 of 697 and 53062 is `GAME_OLD_CDROM0`;
  - pak0 of 697 and 43990 is `GAME_OLD_OEM0`;
  - pak1 of 525 and 47762 is `GAME_OLD_CDROM1`;
  - pak2 of 183 and 43596 is `GAME_OLD_OEM2`.

  In `portals`, pak3 of 245 and 1478 is `GAME_PORTALS`. Any other pak of those two directories, a
  known pak in the other directory (`Raven didn't ship like that`), a pak numbered 4 or more but
  pak4's `hw` cases (H2-8.10), and every pak of a later game directory sets `GAME_MODIFIED`.
- **H2-8.6** After `data1`, `GAME_REGISTERED0` and `GAME_REGISTERED1` together make the registered
  game, `GAME_OEM0` and `GAME_OEM2` the OEM game, and the two old CD and two old OEM paks their old
  releases. The install then fails with one of three errors, tested in this order:
  - `Bad Hexen II installation: mixed data from incompatible versions`, when it mixes the 1.11 pak0
    with the old pak1, the 1.11 pak1 with the old pak0, an OEM pak2 with a registered or demo game,
    or a full-game pak1 with a demo or OEM pak.
  - `Old version of Hexen II demo isn't supported`, for the old demo.
  - `You must patch your installation with Raven's 1.11 update`, for any old CD or OEM pak.
- **H2-8.7** The registered game sets the setting `registered` to 1, the OEM game `oem` to
  1, and the demo neither; with none of the three the install fails with `Unable to find a
  proper Hexen II installation`. The registered game then reads `gfx/pop.lmp`, which must be
  found and hold at least 256 bytes matching Quake's table (FS-4.2), else it fails with
  `Unable to verify retail version data.`. A game that is not registered fails with `You must
  have the full version of Hexen II to play modified games` when any pak set
  `GAME_MODIFIED`.
- **H2-8.8** The mission pack's directory `portals` is added after `data1` for `-portals`,
  `-missionpack` or `-h2mp`, or when the first `-game`'s value is `portals` in any case.
  Without the registered game this fails with `Portal of Praevus requires registered version
  of Hexen II`, and with no `GAME_PORTALS` pak in it with `Missing or invalid mission pack
  installation`. With the mission pack added, `gameflags` holds `GAME_PORTALS`, which
  `Host_Class_f` reads (H2-13.6).
- **H2-8.9** Then the first `-game`, without the registered game, fails with `You must have the full
  version of Hexen II to play modified games`, whether or not it has a value. Its value, when it has
  one, goes to `FS_Gamedir`:
  - A value that is empty, is `.`, or has `..`, `/`, `\` or `:` in it fails with `gamedir should be
    a single directory name, not a path`.
  - `data1`, `portals` and `hw`, in any case, add nothing.
  - Any other value is added as `FS_AddGameDirectory` adds `data1`.
- **H2-8.10** `hw`'s pak4 has 102 files and CRC 41062. The old ones have 98 files and CRC 25864.
  Each is `GAME_HEXENWORLD` only when it is in `hw`, which the `hexen2` build never adds as a base
  directory. Anywhere else a pak4 sets `GAME_MODIFIED` (H2-8.5).
- **H2-8.11** The preview host refuses to start under Hexen II when it is given more than one
  `-game`. The message names the folders and says to give the mission pack with `-portals` and the
  mod with `-game`. uHexen2 reads the first only (H2-8.9), so it would leave the others out of the
  search path without a word.
- **H2-8.12** So a Hexen II project is built on no add-on or on the mission pack, `portals`
  (PRJ-2.14), alone. Play refuses a project built on another of the install's folders, before it
  makes the run root. The message names the folder and says Hexen II can be built only on the
  mission pack. A host started anyway would refuse its two `-game` folders (H2-8.11).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| The base game directory | `data1` | `FS_Init`, `FS_AddGameDirectory ("data1", true)` |
| The mission pack's directory | `portals` | `FS_Init`, `FS_AddGameDirectory ("portals", true)` |
| HexenWorld's directory | `hw` | `FS_Gamedir` |
| Pak numbers tried | 0 to 9 | `FS_AddGameDirectory`, `for (i = 0; i < 10; i++)` |
| `MAX_FILES_IN_PACK` | 2048 | `common/pakfile.h` |

### Test vectors

| Input | Expected | Statement |
| --- | --- | --- |
| `data1/pak0.pak` and `data1/pak1.pak` of 1.11, a loose `data1/progs.dat` | The loose file found first; registered | H2-8.2, H2-8.7 |
| `data1/pak0.pak` and `data1/pak2.pak`, no `pak1.pak` | Both paks on the path | H2-8.2 |
| A pak with the same name twice | The later entry found | H2-8.4 |
| A modified pak0, no pak1 | `You must have the full version of Hexen II to play modified games` | H2-8.7 |
| The demo's pak0 and `-game mod` | `You must have the full version of Hexen II to play modified games` | H2-8.9 |
| The registered game and `-game ../x` | `gamedir should be a single directory name, not a path` | H2-8.9 |

## H2-9 Finding an install

**Sources:**

- FS-6 in [`filesystem.md`](filesystem.md), whose rules this follows with Hexen II's names.
- The sizes and MD5 checksums in the comments beside `pakdata`, `demo_pakdata`, `oem0_pakdata` and
  `old_pakdata` in `engine/h2shared/quakefs.c`
  (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).
- Hexen II's Steam store page, `https://store.steampowered.com/app/9060/`, fetched on 2026-12-09.
- The GOG installer's `goggame-1798886022.info`, whose `gameId` is `1798886022`, read from Justin's
  GOG install on 2026-12-09.

Like FS-6, this is this project's own rule: uHexen2 is given its base directory.

### Behaviour

- **H2-9.1** A folder is a Hexen II base directory when it holds `data1` and `data1` holds
  `pak0.pak`, both names matched as FS-3.7 matches them. Every other directory of it that
  holds any of `pak0.pak` to `pak9.pak` is one of its game directories, since the mission
  pack's `portals` holds only `pak3.pak` (H2-8.2). Hexen II has no rerelease, so FS-5.1's
  `rerelease` folder and FS-6.6's `dos` folder are not looked for. A folder the user chooses
  is accepted as FS-6.1 and FS-6.7 accept one, with `data1` for `id1`, any of `pak0.pak` to
  `pak9.pak` for `pak0.pak`, and `steamapps/appmanifest_9060.acf` for a steamcmd download.
- **H2-9.2** Steam's Hexen II is app 9060: its folder is `steamapps/common/<installdir>` of
  each Steam library, with `installdir` read from `steamapps/appmanifest_9060.acf`. With no
  manifest there is no folder, as no published source gives Steam's default. GOG's is product
  `1798886022`: the registry's `path` for it on Windows, a folder of a GOG library holding
  `goggame-1798886022.info`, and Heroic's `installed.json` entry whose `appName` is it.
- **H2-9.3** Raven's paks are known files (FS-6.2) by the sizes and MD5 checksums uHexen2
  records: the `hexen2` rows of `FS_KNOWN_FILES`. Justin's GOG install's `data1/pak0.pak`
  (22,704,056 bytes, `c9675191e75dd25a3b9ed81ee7e05eff`) and `data1/pak1.pak` (75,601,170
  bytes, `c2ac5b0640773eed9ebe1cda2eca2ad0`) are the 1.11 rows.
- **H2-9.4** Checking a Hexen II install identifies `data1/pak0.pak`, `data1/pak1.pak` and
  `data1/pak2.pak` when present, and each game directory's first pak. It holds one of the editions
  H2-8.7 finds by directory CRC:
  - the registered game, when `pak0.pak` and `pak1.pak` are the 1.11 rows;
  - the OEM game, when `pak0.pak` and `pak2.pak` are the OEM 1.10 rows;
  - the demo, when `pak0.pak` is the 1.11 demo's.

  It reports no missing file: H2-8 says what is wrong with an install when the game starts.

## H2-10 The map format

**Source:** `common/bspfile.h`, `MAX_MAP_HULLS`, `dmodel_t`; `engine/h2shared/sv_model.c`,
`Mod_LoadSubmodels`, `Mod_MakeHulls`, `Mod_LoadBrushModel`, `Mod_LoadModel`;
`engine/h2shared/gl_model.c`, `Mod_LoadAliasModel`, `Mod_LoadAliasModelNew`,
`Mod_LoadAliasFrame`, `Mod_LoadAliasGroup`, `R_AliasTransformVector`, `Mod_LoadSpriteModel`;
`common/genmodel.h`, `RAPOLYHEADER`, `ALIAS_NEWVERSION`, `newmdl_t`, `dnewtriangle_t`;
`engine/h2shared/gl_mesh.c`, `StripLength`; `engine/h2shared/pr_cmds.c`,
`PF_precache_model`, `PF_setpuzzlemodel` (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 12 | `float[3]` | `mins` |
| 12 | 12 | `float[3]` | `maxs` |
| 24 | 12 | `float[3]` | `origin` |
| 36 | 32 | `int[8]` | `headnode` |
| 68 | 4 | `int` | `visleafs` |
| 72 | 4 | `int` | `firstface` |
| 76 | 4 | `int` | `numfaces` |

### Behaviour

- **H2-10.1** Hexen II's maps are BSP29 with Quake's lumps (BSP-1) but for the models:
  `#define MAX_MAP_HULLS 8`, so `dmodel_t`, `int headnode[MAX_MAP_HULLS];` among Quake's
  other fields, is 80 bytes, and `Mod_LoadSubmodels` reads all eight head nodes,
  `for (j = 0; j < MAX_MAP_HULLS; j++) out->headnode[j] = LittleLong (in->headnode[j]);`.
  The version number is Quake's, so the file does not say which game it is for: the reader
  is told. A model lump whose size is not a multiple of the game's model size fails to load
  with BSP-1.4's error, `Host_Error ("%s: funny lump size in %s", ...)` in uHexen2.
- **H2-10.2** `Mod_LoadBrushModel` gives hull 0 `bm->headnode[0]` and hulls 1 to 7 `bm->headnode[j]`
  and checks none of them. This reader requires the head nodes of hulls 0 to 5, the hulls
  `Mod_MakeHulls` sizes, to name a node or clipnode. It requires the same of Quake's hulls 0 to 2,
  whose hull 3 is unused (BSP-11.3). Hulls 6 and 7 have no size, so their head nodes are not
  checked.
- **H2-10.3** `Mod_MakeHulls` sizes the hulls:
  - hull 1, the player's, is (-16, -16, -24) to (16, 16, 32), as Quake's;
  - hull 2, `//scorpion`, is (-24, -24, -20) to (24, 24, 20);
  - hull 3, `//crouch`, is (-16, -16, -12) to (16, 16, 16);
  - hull 4, `//hydra`, is (-8, -8, -8) to (8, 8, 8) outside the HexenWorld build (`#ifdef H2W`,
    (-40, -40, -42) to (40, 40, 42));
  - hull 5, `//golem`, is (-48, -48, -50) to (48, 48, 50).
- **H2-10.4** `Mod_LoadEntities` (`engine/h2shared/sv_model.c` and `gl_model.c` alike), while
  `external_ents` is set (`cvar_t external_ents = {"external_ents", "1", CVAR_ARCHIVE};`),
  tries one file, the map's name with `COM_StripExtension` and `.ent` added, printing
  `Con_DPrintf("trying to load %s\n", entfilename);`: there is no name with the lump's CRC
  (BSP-19.1). It ignores a file whose `path_id` is below the map's, `"ignored %s from a
  gamedir with lower priority\n"`, and otherwise takes it, `"Loaded external entity file
  %s\n"`, both through `Con_DPrintf`, as BSP-19.2 and BSP-19.4 say for QuakeSpasm.
- **H2-10.5** The listen game loads every model it precaches (`sv.models[i] = Mod_ForName (s,
  true);` under `#ifndef SERVERONLY`, `PF_precache_model`, `PF_precache_model2` to
  `PF_precache_model4`, `PF_precache_puzzle_model`, `PF_setpuzzlemodel`), and `setmodel` and
  `setpuzzlemodel` size an entity by the model's bounds (H2-4.9, H2-4.27). An alias model's
  bounds are not MDL-1.7's: `gl_model.c`'s `Mod_LoadAliasModel` starts from
  `aliasmins[0] = aliasmins[1] = aliasmins[2] = 32768;` and `aliasmaxs[...] = -32768;`, takes
  every vertex of every pose, a group's frames included (`Mod_LoadAliasFrame`,
  `Mod_LoadAliasGroup`), through `R_AliasTransformVector`, which is MDL-5.3's position (the
  matrix's other entries are 0), and keeps `mod->mins[0] = aliasmins[0] - 10;` and
  `mod->maxs[0] = aliasmaxs[0] + 10;`, and the same for y and z, in single precision. A sprite's are MDL's
  (`Mod_LoadSpriteModel`, `-psprite->maxwidth/2` to `psprite->maxwidth/2`). The dedicated
  server, h2ded, built with `SERVERONLY`, loads only brush models (`sv_model.c`'s
  `Mod_LoadModel` calls `Mod_LoadBrushModel` alone, and the precache builtins skip
  `Mod_ForName`), so there an alias model's entity is sized (0, 0, 0) to (0, 0, 0).
- **H2-10.6** Hexen II reads a second alias format beside id's: `Mod_LoadModel` dispatches on
  the first word, "`case RAPOLYHEADER: Mod_LoadAliasModelNew (mod, buf); break;`" beside
  "`case IDPOLYHEADER: Mod_LoadAliasModel (mod, buf);`", where `genmodel.h` has "`#define
  RAPOLYHEADER (('O'<<24)+('P'<<16)+('A'<<8)+'R')`", the bytes `RAPO`. Its version is
  "`#define ALIAS_NEWVERSION 50`", refused otherwise with "`%s has wrong version number (%i
  should be %i)`". Its header, `newmdl_t`, is id's `mdl_t` (MDL-1) followed by "`int
  num_st_verts;`", 88 bytes. The mission pack's models are in this format (100 of
  `portals/pak3.pak`'s 108). Quake's engine reads only `IDPO`.
- **H2-10.7** `Mod_LoadAliasModelNew` reads `num_st_verts` texture coordinates, not
  `numverts`: "`pheader->version = LittleLong (pinmodel->num_st_verts); //hide num_st in
  version`", then "`for (i = 0; i < pheader->version; i++)`" over the `stvert_t`s, and the
  triangles start after them, "`pintriangles = (dnewtriangle_t *)&pinstverts[pheader->version];`".
  The count is not checked: below 0 reads no coordinates and puts the triangles over the
  header, and over `MAXALIASVERTS` (2000) writes past "`stvert_t stverts[MAXALIASVERTS];`".
  We refuse both as undefined: a count below 0 always, one over 2000 where id's limits are
  checked (MDL-6).
- **H2-10.8** A `dnewtriangle_t` is "`int facesfront; unsigned short vertindex[3]; unsigned
  short stindex[3];`", each index read with "`LittleShort (pintriangles[i].vertindex[j])`" and
  "`LittleShort (pintriangles[i].stindex[j])`" into `gl_model.h`'s `mtriangle_t`, whose
  "`unsigned short vertindex[3]; unsigned short stindex[3];`" keep it unsigned, so 0xffff is
  65535. A triangle names its texture coordinate apart from its vertex; id's format's loader
  sets "`triangles[i].stindex[j] = triangles[i].vertindex[j];`", and the mesh builder reads
  `stindex` for the skin's s and t in both (`StripLength`, "`stripstverts[0] =
  last->stindex[(startv)%3];`"). An index not below `num_st_verts` is not checked and reads
  past the coordinates; we refuse it as undefined.
- **H2-10.9** Hexen II's loaders check an alias model's header in their own order, the same in
  both: after the version, "`if (pheader->skinheight > MAX_SKIN_HEIGHT)`", "`if
  (pheader->numverts <= 0)`", "`if (pheader->numverts > MAXALIASVERTS)`", "`if
  (pheader->numtris <= 0)`" and "`if (numframes < 1) Sys_Error ("%s: Invalid # of frames:
  %d", __thisfunc__, numframes);`", before the skins, where id's checks the frames after the
  triangles (MDL-1.4). Neither has id's `skinwidth & 3` check, so a skin width not a multiple
  of 4 loads. id's format's indices are stored as `mtriangle_t`'s, "`triangles[i].vertindex[j]
  = (unsigned short)LittleLong (pintriangles[i].vertindex[j]);`", the `int` truncated to its
  low 16 bits. Quake's loader keeps MDL-1.4's checks and order.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_H2_MAX_MAP_HULLS` | 8 | `common/bspfile.h`, `MAX_MAP_HULLS` |
| `BSP_H2_MODEL_SIZE` | 80 | `common/bspfile.h`, `sizeof(dmodel_t)` |
| `BSP_H2_HULL2_MINS`, `BSP_H2_HULL2_MAXS` | (-24, -24, -20), (24, 24, 20) | `engine/h2shared/sv_model.c`, `Mod_MakeHulls` |
| `BSP_H2_HULL3_MINS`, `BSP_H2_HULL3_MAXS` | (-16, -16, -12), (16, 16, 16) | `engine/h2shared/sv_model.c`, `Mod_MakeHulls` |
| `BSP_H2_HULL4_MINS`, `BSP_H2_HULL4_MAXS` | (-8, -8, -8), (8, 8, 8) | `engine/h2shared/sv_model.c`, `Mod_MakeHulls` |
| `BSP_H2_HULL5_MINS`, `BSP_H2_HULL5_MAXS` | (-48, -48, -50), (48, 48, 50) | `engine/h2shared/sv_model.c`, `Mod_MakeHulls` |
| `MDL_H2_BOUNDS_START` | 32768 | `engine/h2shared/gl_model.c`, `Mod_LoadAliasModel` |
| `MDL_H2_BOUNDS_MARGIN` | 10 | `engine/h2shared/gl_model.c`, `Mod_LoadAliasModel` |
| `MDL_H2_MAGIC` | `RAPO` | `common/genmodel.h`, `RAPOLYHEADER` |
| `MDL_H2_VERSION` | 50 | `common/genmodel.h`, `ALIAS_NEWVERSION` |
| `MDL_H2_HEADER_SIZE` | 88 | `common/genmodel.h`, `sizeof(newmdl_t)` |

## H2-11 The world

**Source:** `engine/hexen2/world.c`, `SV_HullForEntity`, `SV_UnlinkEdict`, `SV_TouchLinks`,
`SV_LinkEdict`, `SV_HullPointContents`, `SV_RecursiveHullCheck`, `SV_ClipMoveToEntity`,
`SV_ClipToLinks`, `SV_Move`; `engine/hexen2/world.h`, `MOVE_WATER`, `MOVE_PHASE`;
`engine/h2shared/sv_model.c`, `Mod_MakeHulls`, `Mod_LoadBrushModel`;
`engine/h2shared/mathlib.h`, `DotProductDBL`, `VectorNegate`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`). Everything else is Quake's
(WORLD-1 to WORLD-7). The world of a map read as Hexen II's (H2-10.1) is clipped this way.

### Behaviour

- **H2-11.1** Hull 0 walks the drawing nodes, and hulls 1 to 5 the clipnodes, each from the
  model's head node for it (H2-10.2) with the box H2-10.3 gives it. `Mod_MakeHulls` sets up
  no clipnodes or planes for hulls 6 and 7, so a walk of them from a clipnode reads through a
  null pointer in C; here it fails as a walk outside its hull does (WORLD-2.1). A walk that
  starts at a contents value reads nothing and returns it.
- **H2-11.2** `SV_HullForEntity (ent, mins, maxs, offset, move_ent)` picks a brush model's hull
  from `move_ent`, the entity the move is for: when `move_ent->v.hull` is not 0,
  `idx = move_ent->v.hull-1;` (the float less one, truncated) names the hull. Otherwise the
  box's size picks it: `size[0] < 3` hull 0, `(size[0] <= 8) && ((int)(sv.edicts->v.spawnflags) & 1)`
  hull 4 (`// Pentacles`), `size[0] <= 32 && size[2] <= 28` hull 3 (`// Half Player`),
  `size[0] <= 32` hull 1 (`// Full Player`), else hull 5 (`// Golem`); hull 2 is only ever
  named. The offset is `clip_mins` less `mins`, and when `(int)move_ent->v.flags & FL_MONSTER`
  and `offset[0] != 0 || offset[1] != 0`, both are set to 0, so a monster's box is not moved
  across. An index outside 0 to 7 reads outside the model's `hulls` in C (`if (!hull)` never
  holds); here it is an error, `hull N is past the eight hulls`. Quake's choice is WORLD-1.4.
- **H2-11.3** `SV_HullPointContents` and `SV_RecursiveHullCheck` place a point against a plane
  that is not axial with `DotProductDBL(plane->normal, p) - plane->dist`, each product and
  sum in `double`, the result stored in a `float`; an axial plane's `p[plane->type] - plane->dist`
  is Quake's. An impact on the back of a plane takes `VectorNegate (plane->normal, ...)`,
  `-(a)[0]` and so on, so a zero component is -0 where Quake's subtraction from the origin
  gives +0 (WORLD-3.7).
- **H2-11.4** `SV_Move` clips the world with `passedict` as `move_ent`, and `SV_ClipToLinks`
  clips each entity with that entity as its own `move_ent`:
  `SV_ClipMoveToEntity (touch, clip->start, ..., clip->end, touch)`. `SV_ClipToLinks` and
  `SV_TouchLinks` go down an area node's back child before its front one: `if (clip->boxmins[node->axis] < node->dist) SV_ClipToLinks(node->children[1], clip); node = node->children[0];`
  (`// order reversed to reduce code` in `SV_TouchLinks`). A trigger in the clipping list is
  `Sys_Error ("Trigger in clipping list (%s)", PR_GetString(touch->v.classname))`.
- **H2-11.5** A `SOLID_BSP` entity with any angle not 0 links with a box of
  `origin` less and plus the largest of `fabs(mins[i])` and `fabs(maxs[i])` on every axis,
  before the item or edge widening (WORLD-6.2). `SV_ClipMoveToEntity` turns a `SOLID_BSP`
  entity's move into its frame when `fabs(ent->v.angles[0]) > 1`, or the same of angle 1 or 2:
  `AngleVectors (ent->v.angles, forward, right, up)` (H2-4.22), then each point becomes
  `DotProduct (temp, forward)`, `-DotProduct (temp, right)` and `DotProduct (temp, up)`. A
  trace that moved (`trace.fraction != 1`) turns its end and its plane's normal back with the
  vectors of the negated angles, before the offset is added back.
- **H2-11.6** `#define MOVE_WATER 3` and `#define MOVE_PHASE 4`. After the hull check, a move
  of `MOVE_WATER`, which is kept in the file's `move_type`, so every clip of that `SV_Move`
  takes it, whose `SV_PointContents (trace.endpos)` (WORLD-2.2) is not `CONTENTS_WATER` ends
  where it started: `trace.endpos` is the start in the hull's frame and `trace.fraction` 0.
  `MOVE_PHASE` skips every entity but a `SOLID_BSP` one, as `MOVE_NOMONSTERS` does, and hits
  monsters with the ±15 box, as `MOVE_MISSILE` does (WORLD-7.1, WORLD-7.2).
- **H2-11.7** A touch that unlinks the next trigger does not end `SV_TouchLinks`'s loop: the loop
  goes on to the trigger after that one. `SV_TouchLinks` points the global `sv_link_next` at its
  loop's next link (`sv_link_next = &lnext;`) and clears it after the loop of each node.
  `SV_UnlinkEdict` moves it on, `if (sv_link_next && *sv_link_next == &ent->area) *sv_link_next =
  ent->area.next;`. A touch that links an entity with its triggers runs another `SV_TouchLinks`,
  which takes the global and clears it. The first loop's next link is then no longer moved on for
  the rest of that touch. After it, as in Quake, the loop goes on to its next trigger only while
  that trigger is still in the list (WORLD-6.7), where C would read the unlinked link.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `H2_MOVE_WATER` | 3 | `engine/hexen2/world.h`, `MOVE_WATER` |
| `H2_MOVE_PHASE` | 4 | `engine/hexen2/world.h`, `MOVE_PHASE` |
| `PENTACLE_SIZE` | 8 | `engine/hexen2/world.c`, `SV_HullForEntity` |
| `HALF_PLAYER_HEIGHT` | 28 | `engine/hexen2/world.c`, `SV_HullForEntity` |

## H2-12 The server frame

**Source:** `engine/hexen2/sv_phys.c`, `SV_Physics`, `SV_Physics_Client`, `SV_CheckVelocity`,
`SV_RunThink`, `SV_PushEntity`, `SV_PushRotate` (the one under `/* NEW */`; the one before it is in `#if 0`),
`SV_Physics_Pusher`, `SV_FlyExtras`, `SV_Physics_Toss`, `SV_CheckWaterTransition`,
`SV_Physics_Step` (the one outside `#ifdef QUAKE2`); `engine/hexen2/sv_user.c`,
`SV_RunClients`; `engine/hexen2/progdefs.h` and `server.h`, the `MOVETYPE_`, `SOLID_` and `FL_`
values (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`). Everything else is Quake's
(PHYS-1 to PHYS-12). A world running Hexen II's progs (H2-1.1) moves this way.

### Behaviour

- **H2-12.1** `SV_Physics` runs `SV_Physics_Step` for `MOVETYPE_STEP` and
  `MOVETYPE_PUSHPULL` (13), and `SV_Physics_Toss` for `MOVETYPE_TOSS`, `MOVETYPE_BOUNCE`,
  `MOVETYPE_BOUNCEMISSILE` (11), `MOVETYPE_FLY`, `MOVETYPE_FLYMISSILE` and `MOVETYPE_SWIM`
  (14). `MOVETYPE_FOLLOW` (12) is run only under `#ifdef QUAKE2`, so it is, with every other
  value, `Sys_Error ("%s: bad movetype %i", __thisfunc__, (int)ent->v.movetype)`. In Quake
  the four values are bad movetypes (PHYS-1.2).
- **H2-12.2** Before an entity's physics, when its `movechain` is not the world, `SV_Physics` keeps
  its origin and angles. After them, when either changed (`VectorCompare`, the floats compared), it
  walks the chain, `for (c = 0; c < 10; c++)  // chain a max of 10 objects`. A free entity ends the
  walk. For each other one:
  - It moves by the change of origin.
  - It turns by the change of angles when `(int)ent2->v.flags & FL_MOVECHAIN_ANGLE`.
  - Its `chainmoved` runs when the origin moved and the field is set, with `self` the chained entity
    and `other` the one that moved.
  - The walk goes to its `movechain`, and ends at the world.
- **H2-12.3** `SV_CheckVelocity` makes each NaN component of the velocity and the origin 0
  (`IS_NAN`), then `w = VectorLength(ent->v.velocity); if (w > sv_maxvelocity.value)` scales
  the velocity by `sv_maxvelocity.value/w` (`// sv_maxvelocity fix by Maddes`), so a fast
  diagonal keeps its direction where Quake bounds each component (PHYS-6.3). `VectorLength` is
  `sqrt` of the float dot product, taken in `double` and stored in the `float` `w`.
- **H2-12.4** `SV_PushEntity` traces `MOVETYPE_FLYMISSILE` and `MOVETYPE_BOUNCEMISSILE` as
  `MOVE_MISSILE`, then `SOLID_TRIGGER` and `SOLID_NOT` as `MOVE_NOMONSTERS`, then `MOVETYPE_SWIM` as
  `MOVE_WATER` (H2-11.6), and the rest as `MOVE_NORMAL`. An entity that is not `SOLID_PHASE` (5)
  goes to the trace's end, except a `MOVETYPE_BOUNCE` one whose trace is `allsolid` or `startsolid`:
  it stays where it was, and the trace returns at once with `fraction` 0, linking and touching
  nothing. A `SOLID_PHASE` entity goes to its trace's end, unless the trace hit an entity with
  `FL_MONSTER` or `MOVETYPE_WALK` (`// Go through MONSTERS and PLAYERS`). Then three steps follow:
  - It is set at the first trace's end, to touch what it hit (`SV_Impact`).
  - It is traced again as `MOVE_PHASE`.
  - It is set at the second trace's end.

  Then, as in Quake, it links with its triggers and touches what the trace that stands hit
  (PHYS-3.6).
- **H2-12.5** `SV_Physics_Pusher` moves a pusher whose `avelocity` is not 0 with `SV_PushRotate`.
  This moves and turns the pusher by `velocity` and `avelocity` times the move time, adds the time
  to `ltime` and links it. Then it looks at every entity from 1 that is not free and not
  `MOVETYPE_PUSH`, `MOVETYPE_NONE`, `MOVETYPE_FOLLOW` or `MOVETYPE_NOCLIP`. It pushes an entity in
  either of two cases:
  - The entity stands on the pusher (`FL_ONGROUND` and its `groundentity`).
  - The entity's box meets the moved box and is in solid (`SV_TestEntityPosition`).

  A pushed entity loses `FL_ONGROUND` unless it is `MOVETYPE_WALK`. The push is `move3`: the move
  plus the change the turn gives the vector from the pusher's new origin to the centre of the
  entity's box (`// Use center of model, like in QUAKE!!!!`), turned by `AngleVectors` of the
  negated turn. There are up to 13 tries, `t` 0 to 12. Each try:
  - takes back the last `testmove` (all but tries 0 and 4);
  - sets the next `testmove` from the `switch`;
  - pushes the entity by `move3`, not by `testmove`, with the pusher `SOLID_NOT` (`//THIS IS VERY
    BAD BAD HACK...`), and adds the turn's yaw to the entity's (all but try 3).

  Try 8 scales the vector to the centre by the move time, and tries 9 to 12 read it. The tries stop
  when the entity is out of solid. One still in solid does not block in either of two cases:
  - `mins[0] == maxs[0]`.
  - It is `SOLID_NOT` or `SOLID_TRIGGER` (`// corpse`). Its `mins[0]` and `mins[1]` become 0 and its
    `maxs` its `mins`.

  Any other blocks, and the push is undone in this order:
  - The entity goes back where it was.
  - The pusher goes back to its origin and angles, and the time is taken back from `ltime`.
  - Its `blocked` runs with `self` the pusher and `other` the entity.
  - Every entity moved goes back, its yaw less the turn's, and is linked without its triggers.
- **H2-12.6** `SV_Physics_Client` runs `MOVETYPE_FLY` and `MOVETYPE_SWIM` players with
  `SV_RunThink`, `SV_CheckWater`, `SV_FlyMove` and `SV_FlyExtras`; its bad movetype is
  `SV_Physics_Client: bad movetype N`, and `SV_WalkMove` tests `sv_nostep.integer`.
  `SV_FlyExtras` sets `FL_ONGROUND` (`// Jumping makes you loose this flag so reset it`); while
  the vertical speed is within -6 to 6 it adds `hoverz`, and when the sum reaches 6 or -6 sets
  `hoverz` to -0.4 or 0.4 and adds it again; otherwise it subtracts
  `sv_player->v.velocity[2] * .1`, the product in `double`. `sv_player` is the global
  `SV_RunClients` sets to each active client in turn, the last active client by the time
  `SV_Physics` runs.
- **H2-12.7** `SV_Physics_Toss` adds no gravity to `MOVETYPE_BOUNCEMISSILE` or
  `MOVETYPE_SWIM`, as to `MOVETYPE_FLY` and `MOVETYPE_FLYMISSILE`. A `MOVETYPE_BOUNCEMISSILE`
  that hit something bounces with a backoff of 2 and never stops on the ground, except that a
  `SOLID_PHASE` one that hit a monster or a walker (`// Solid phased missiles don't bounce on
  monsters or players`) returns before its velocity is clipped or its water checked.
- **H2-12.8** `SV_CheckWaterTransition` sounds `misc/hith2o.wav` where Quake's sounds
  `misc/h2ohit1.wav` (PHYS-4.4).
- **H2-12.9** `SV_Physics_Step`'s landing sound is `fx/thngland.wav` where Quake's is
  `demon/dland2.wav`, and an entity with `FL_MONSTER` lands without it (PHYS-5.1).
- **H2-12.10** `SV_RunThink` runs one think, as Quake's (PHYS-2.1): `if (thinktime <= 0 ||
  thinktime > sv.time + host_frametime) return true;`, then the think, then `return
  !ent->free;`. A think that sets a `nextthink` still inside the frame waits for the next
  frame, where QuakeWorld's thinks again (QW-6.1).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `MOVETYPE_BOUNCEMISSILE` | 11 | `engine/hexen2/server.h` |
| `MOVETYPE_FOLLOW` | 12 | `engine/hexen2/server.h` |
| `MOVETYPE_PUSHPULL` | 13 | `engine/hexen2/server.h` |
| `MOVETYPE_SWIM` | 14 | `engine/hexen2/server.h` |
| `H2_SOLID_PHASE` | 5 | `engine/hexen2/server.h`, `SOLID_PHASE` |
| `FL_MOVECHAIN_ANGLE` | 32768 | `engine/hexen2/server.h` |
| `MAX_CHAIN` | 10 | `engine/hexen2/sv_phys.c`, `SV_Physics` |
| `ROTATE_TRIES` | 13 | `engine/hexen2/sv_phys.c`, `SV_PushRotate` |
| `HOVER_INC` | 0.4 | `engine/hexen2/sv_phys.c`, `hoverinc` |
| `HOVER_BAND` | 6 | `engine/hexen2/sv_phys.c`, `SV_FlyExtras` |
| `H2_BOUNCE_MISSILE` | 2 | `engine/hexen2/sv_phys.c`, `SV_Physics_Toss` |

## H2-13 The server's messages

**Sources**, in sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`:

- `engine/hexen2/protocol.h`: `PROTOCOL_RAVEN_112`, `PROTOCOL_VERSION`, `svc_*`, `entity_state_t`,
  `U_*`, `entity_state2_t`, `client_frames_t`, `client_state2_t`, `SC1_*`, `SC2_*`.
- `engine/h2shared/msg_io.c`: `MSG_WriteCoord`, `MSG_WriteAngle`, `MSG_WriteAngle16`.
- `engine/hexen2/sv_main.c`: `SV_CreateBaseline`, `SV_ConnectClient`, `SV_SaveSpawnparms`,
  `SV_SendServerinfo`, `SV_GetLevelname`, `SV_Init`, `SV_SpawnServer`, `SV_PrepareClientEntities`,
  `SV_ModelIndex`, `SV_SendClientDatagram`, `SV_WriteClientdataToMessage`, `SV_StartSound`,
  `SV_StopSound`, `SV_UpdateSoundPos`, `SV_StartParticle2`, `SV_StartParticle3`,
  `SV_StartParticle4`.
- `engine/hexen2/host_cmd.c`: `Host_Spawn_f`, `Host_Class_f`, `Host_Map_f`.
- `engine/h2shared/pr_edict.c`: `PR_LoadProgs`, `ED_ParseEdict`, `ED_LoadFromFile`, `PR_Init`.
- `engine/hexen2/sv_user.c`: `SV_ReadClientMessage`, `SV_SetIdealPitch`.
- `engine/hexen2/cl_main.c`: `CL_SignonReply`, `CL_ClearState`.
- `engine/hexen2/cl_parse.c`: `CL_ParseServerMessage`, `CL_ParseUpdate`.
- `engine/hexen2/cl_input.c`: `CL_SendMove`.
- `engine/hexen2/server.h`: `client_t`, `FL_*`, `datagram_buf`, `msgbuf`, `signon_buf`,
  `SPAWNFLAG_*`.
- `engine/hexen2/net.h`: `NET_MAXMESSAGE`.
- `engine/hexen2/quakedef.h`: `MAX_MSGLEN`, `MAX_SOUNDS_OLD`.
- `engine/hexen2/sv_effect.c`: `SV_SendEffect`, `SV_UpdateEffects`.
- `engine/h2shared/pr_cmds.c`: `PF_rain_go`, `PF_particleexplosion`, `PF_doWhiteFlash`,
  `PF_plaque_draw`, `PF_lightstylestatic`, `PF_ambientsound`, `PF_makestatic`, `PF_starteffect`,
  `PF_endeffect`.
- `engine/hexen2/host.c`: `Host_InitLocal`.
- `engine/h2shared/cvar.c`: `Cvar_Set`.

Everything else is Quake's (NET-1 to NET-7, PHYS-10).

### Behaviour

- **H2-13.1** A Hexen II server speaks `#define PROTOCOL_VERSION (PROTOCOL_RAVEN_112)`, 19,
  whatever `sv_protocol` says. `MSG_WriteCoord` writes the short `(int)(f * 8.0f + 0.5f)` when
  `f >= 0`, else `(int)(f * 8.0f - 0.5f)`, all in floats; `MSG_WriteAngle` the byte
  `(int)(f*(256.0f/360.0f) + 0.5f) & 255`, or `- 0.5f` for a negative angle
  (`// LordHavoc: round to nearest value, rather than rounding toward zero`); and
  `MSG_WriteAngle16` the short `(int)(f*(65536.0f/360.0f) + 0.5f) & 65535` the same way.
- **H2-13.2** `SV_CreateBaseline` makes a baseline for each edict not free that is a client's
  slot or has a `modelindex`. A client's slot has model 0 (`//SV_ModelIndex("models/paladin.mdl");`)
  and its own number as its colormap; any other edict colormap 0 and `SV_ModelIndex` of its
  model. `entity_state_t` keeps the frame, skin, colormap, `scale`, `drawflags` and `abslight`
  as bytes: `scale = (int)(svent->v.scale*100.0)&255`, `abslight = (int)(svent->v.abslight*255.0)&255`
  (in `double`), and the frame, skin and drawflags the float converted to an `int` and kept to
  its low byte. The signon gets `svc_spawnbaseline` (22), the edict as a short, the model as a
  short, then the frame, colormap, skin, scale, drawflags and abslight as bytes, then each
  axis's coordinate and angle (H2-13.1).
- **H2-13.3** `SV_ConnectClient` runs no `SetNewParms`: a new client's parms are the zeros its
  `memset` left (`//	PR_ExecuteProgram (*sv_globals.SetNewParms);`), and a loaded game's are
  the ones it saved. `SV_SaveSpawnparms` keeps `serverflags` but runs no `SetChangeParms`, so
  each client carries the parms it had. `Host_Spawn_f` clears the client's edict and runs
  `ClientConnect` and `PutClientInServer` only `if (!ent->v.stats_restored || deathmatch.integer)`,
  `integer` being `(int) var->value`; it sets `team` and `netname` as Quake's does, and not the
  colormap (`//ent->v.colormap = NUM_FOR_EDICT(ent);`).
- **H2-13.4** `ED_ParseEdict` reads two keys of any entity, after it drops a key starting with
  `_` and before it looks for a field, compared with `q_strcasecmp`: `MIDI`, whose value
  `q_strlcpy` copies into `char midi_name[128]`, keeping 127 bytes, and `CD`, whose value sets
  `byte cd_track` to `(byte)atoi(com_token)`, the low byte. Neither is then a field. Both are
  empty and 0 for a level none sets, as the server's state starts cleared.
- **H2-13.5** `SV_SendServerinfo` first writes `svc_print` of `"%c\nVERSION %4.2f SERVER (%i CRC)"`
  with 2, `ENGINE_VERSION` 1.29 and the progs CRC. It then writes `svc_serverinfo`, the protocol as
  a long and `maxclients` as a byte. The game type follows:
  - `GAME_DEATHMATCH`, 1, when `!coop.integer && deathmatch.integer`. The short `sv_kingofhill`
    comes after it, `if (sv_protocol > PROTOCOL_RAVEN_111)`, so always. Only `SV_Init` sets
    `sv_kingofhill`, to 0.
  - `GAME_COOP`, 0, otherwise.

  Then the level name `SV_GetLevelname` gives: `(int)` of the world's float field `message`, when it
  is above 0 and at most `host_string_count`, names line `idx - 1` of `strings.txt` (H2-6.2);
  otherwise the world's `netname`. Then come, in order:
  - the models and the sounds from index 1 to the first empty one, each list ended by a 0 byte, as
    Quake's (NET-2.2);
  - `svc_cdtrack` with `cd_track` twice;
  - `svc_midi_name`, 36, with the MIDI name;
  - `svc_setview` with the client's edict as a short;
  - `svc_signonnum` 1.
- **H2-13.6** Hexen II's `SV_ReadClientMessage` lets a client run `playerclass` beside Quake's
  commands (PHYS-11.1), and its `CL_SignonReply` sends `playerclass %i` of `cl_playerclass.integer`
  (`_cl_playerclass`, `"1"`) between `name` and `color`. `Host_Class_f` from a client depends on its
  arguments:
  - With none it prints `"playerclass" is %d ("%s")` with `cl_playerclass.integer` and its name. The
    name is `Paladin`, `Crusader`, `Necromancer`, `Assassin` or `Demoness`, or `unknown` outside 1
    to 5.
  - With one argument, that argument is the class. With more, the whole rest of the line is. Either
    is read by `atof` into a float.

  One below 0 or above 5 prints `Invalid player class.`. Class 5 prints `That class is only
  available in the mission pack.` without `GAME_PORTALS` (H2-8.8), and `progs.dat in use doesn't
  support that class.` while the server is active with a progs whose CRC is not `PROGS_V112_CRC`,
  26905. In a loaded game, or when the client has a class already, the edict's `playerclass`, when
  not 0, else the client's, replaces it. The client's and its edict's `playerclass` take it,
  `ClassChangeWeapon` runs with `self` the client, and `svc_updateclass`, 37, with the slot and
  `(byte)` of the class goes to the reliable datagram. `SV_ConnectClient`'s `memset` leaves a new
  client's class 0; `Host_Spawn_f` sets the edict's `playerclass` to the client's when it clears the
  edict, and its spawn message writes `svc_updateclass` with each slot's class after the slot's
  `svc_updatename`.
- **H2-13.7** Hexen II's server and host register their own settings: Quake's
  (PHYS-12.1) with `sv_maxspeed` `"640"`, and `_cl_playerclass` `"1"`, `sv_altnoclip` `"1"`,
  `sv_idealrollscale` `"0.8"`, `sv_walkpitch` `"0"`, `sv_flypitch` `"20"`,
  `sv_sound_distance` `"800"`, `sv_update_player`, `sv_update_monsters`,
  `sv_update_missiles` and `sv_update_misc` `"1"`, `sys_adaptive` `"1"` and
  `max_temp_edicts` `"30"`.
- **H2-13.8** `SV_SpawnServer` sets `deathmatch` to `"0"` `if (coop.integer)`, and the skill to
  `skill.integer` clamped to 0 to 4, written back with `Cvar_SetValue`. It sets the global
  `coop` to `coop.value` `if (coop.integer)`, else `deathmatch` to `deathmatch.value`, so the
  other stays 0, and `randomclass` to `randomclass.value` when the progs has the global.
  `ED_LoadFromFile` frees an entity whose integer `spawnflags` has, `if (deathmatch.integer)`,
  `SPAWNFLAG_NOT_DEATHMATCH` (0x8000); else `if (coop.integer)` `SPAWNFLAG_NOT_COOP`
  (0x10000); else `SPAWNFLAG_NOT_SINGLE` (0x20000), or the flag of the class
  `cl_playerclass.integer` names: `SPAWNFLAG_NOT_PALADIN` (0x100) for 1, `SPAWNFLAG_NOT_CLERIC`
  (0x200) for 2, `SPAWNFLAG_NOT_NECROMANCER` (0x400) for 3 and for 5, the Demoness
  (`SPAWNFLAG_NOT_DEMON is NOT used`), `SPAWNFLAG_NOT_THEIF` (0x800) for 4, none for another
  number. Then, by the skill, `SPAWNFLAG_NOT_EASY` (0x1000) at 0, `SPAWNFLAG_NOT_MEDIUM`
  (0x2000) at 1 and `SPAWNFLAG_NOT_HARD` (0x4000) at 2 and above.
- **H2-13.9** Hexen II's `SV_ModelIndex` of a name not precached is no error: it prints
  `"%s: model %s not precached\n"` with `SV_ModelIndex` and the name, and returns 0.
- **H2-13.10** `SV_SendClientDatagram` writes the entities with `SV_PrepareClientEntities` where
  Quake's has `SV_WriteEntitiesToClient`. Each client has `client_state2_t`'s seven frames,
  `frames[0]` the reference, of at most `MAX_CLIENT_STATES` (150) entries in edict order, and the
  bytes `current_frame`, `last_frame`, `current_sequence` and `last_sequence`, all 0 after
  `SV_ConnectClient`'s `memset`s. First the frame moves on, by the first of these that holds:
  - `last_sequence != current_sequence`: `current_frame++`, at most `MAX_FRAMES+1`, 6.
  - `last_frame` is `CLIENT_FRAME_INIT` (255), 0 or 6: `current_frame = 1` and `current_sequence++`,
    a byte that wraps.
  - `last_frame` is from 1 to `current_frame`: `frames[last_frame]` becomes the reference. Each of
    its entries with `ENT_CLEARED` counts in its edict's `ClearCount[client_num]`: `++` below
    `CLEAR_LIMIT` (2), and at 2 set to 3 with the flag dropped. Then `current_frame = 1` and
    `current_sequence++`.
  - Otherwise: `current_frame++`, at most
  6. The frame `current_frame` is emptied for the build, `last_frame` set to
  `CLIENT_FRAME_RESET` (254), and `svc_reference` (47) written with `current_frame` and
  `current_sequence`.
- **H2-13.11** The update rates: `sv_update_player`, `sv_update_monsters`,
  `sv_update_missiles` and `sv_update_misc`, each `integer` when not 0, send their kind in a
  sequence when `current_sequence % n == 0`, and at 0 never. The client sees from its
  `cameramode` edict's origin when the field is set, else from `origin + view_ofs`, through
  `SV_FatPVS`. Each edict from 1 to `num_edicts - 1` is removed when its `effects ==
  EF_NODRAW` (128), compared as a float, and, unless it is the client's own, when it has no
  `modelindex` or an empty model, or touches no leaf of the PVS. One not removed is ignored by
  its kind, `flagtest = (long)ent->v.flags`: `FL_CLIENT` (8) the player's rate, else
  `FL_MONSTER` (32) the monsters', else `MOVETYPE_FLYMISSILE`, `MOVETYPE_BOUNCEMISSILE` or
  `MOVETYPE_BOUNCE` the missiles', else the misc rate. An edict the reference holds and is
  removed goes into the remove list; one it does not hold, removed or ignored, is skipped;
  otherwise its entry starts from the reference's, or else from its baseline with no flags.
  When its `ClearCount[client_num]` is below 2 that entry is zeroed but for the edict number,
  the reference's own entry when it is one. The entry is copied into the build, and an
  ignored edict goes no further. `SV_CreateBaseline` sets each `ClearCount` it makes a
  baseline for to 99 (`memset (svent->baseline.ClearCount, 99, ...)`), and a baseline cleared
  (H2-5.4) has them 0, so a new edict is sent cleared until the client has acknowledged two
  frames that sent it. An ignored edict past the 150th entry has its entry written past the
  array in `uHexen2`, which is undefined; ours keeps it.
- **H2-13.12** An update's bits, against the entry:
  - `U_ORIGIN1` to `U_ORIGIN3` when `miss = ent->v.origin[i] - ref_ent->origin[i]`, a float, is
    below -0.1 or above 0.1 in double.
  - `U_ANGLE1` to `U_ANGLE3` when the angle differs.
  - `U_NOLERP` for `MOVETYPE_STEP`.
  - `U_COLORMAP` (1<<19), `U_SKIN` (1<<16, the skin or the drawflags), `U_FRAME` and `U_EFFECTS`
    (1<<17) when the entry's byte differs from the float field. The entry keeps the field's low
    byte.
  - `U_MODEL` when the model differs from the entry's short. The model is `modelindex`. With
    `FL_CLASS_DEPENDENT` (2097152) and a model, it is `SV_ModelIndex` (H2-13.9) of the model's name
    with its byte at `strlen - 5` replaced by `client->playerclass + 48`.
  - `U_SCALE` (1<<18) when `(int)(scale * 100.0) & 255` or `(int)(abslight * 255.0) & 255` differs.
  - `U_CLEAR_ENT` (1<<11), the entry flagged `ENT_CLEARED`, while the `ClearCount` is below 2.

  A `flagtest & 0xff000000` is the error `Invalid flags setting for class %s` with the classname. An
  edict with no bits that the reference holds is not written. Any other is written with
  `U_LONGENTITY` from edict 256, `U_MOREBITS` when the bits are 256 or more, and `U_MOREBITS2`
  (1<<15) at 65536 or more. The bytes are, in order:
  - the byte `bits | U_SIGNAL`, then the second and third bytes when flagged;
  - the edict as a short or a byte;
  - the model as a short;
  - the frame, the colormap, the skin and the drawflags, and the effects;
  - each axis's coordinate then angle;
  - the scale and the abslight, each as a byte of the field.

  The loop ends once the build holds 150 entries; then `svc_clear_edicts` (48), the count of the
  remove list as a byte and each edict as a short. A model name shorter than 5 bytes is written
  before its buffer in `uHexen2`, which is undefined; ours leaves the name as it is.
- **H2-13.13** The client, after `CL_ClearState` (`reference_frame` 199, `need_build` 2),
  reads `svc_reference`: when `need_build` is 2, or the sequence differs from the last one it
  read, `reference_frame` becomes the frame and `need_build` 1; otherwise `need_build` 0. Once
  it has read an entity update (`cls.signon = SIGNONS`, `CL_ParseUpdate`), `CL_SendMove`
  sends `clc_frame` with `reference_frame` and its sequence before each move, and
  `SV_ReadClientMessage` sets `last_frame` and `last_sequence` from them. The simulation
  models the local client this way, reading the datagram as soon as it is sent.
- **H2-13.14** Hexen II's `SV_WriteClientdataToMessage` sends the damage and the fixangle as Quake's
  (NET-4.1, NET-4.3); its `SV_SetIdealPitch` returns at once for `MOVETYPE_FLY`, and traces with the
  player's `hull` set to 0, put back after, `sv_player->v.hull = save_hull;`. Then come the view
  bits. With `send_all_v`, which `SV_ConnectClient` and a new map set, they are `SU_VIEWHEIGHT`,
  `SU_IDEALPITCH`, `SU_IDEALROLL` (1<<8), the three `SU_PUNCH` and `SU_VELOCITY` bits,
  `SU_WEAPONFRAME`, `SU_ARMOR` and `SU_WEAPON`. Otherwise each is set only when its field differs
  from `client->old_v`'s. The fields are `view_ofs[2]`, `idealpitch`, `idealroll`, `punchangle`,
  `velocity`, `weaponframe`, `armorvalue` and the `weaponmodel` string. `SU_ONGROUND` follows
  `FL_ONGROUND`. The `static` `next_count` counts every client data; at 3 it starts over and the
  `static` `next_update` moves on, 0 to 11 in turn, adding `SU_VIEWHEIGHT`, `SU_IDEALPITCH`,
  `SU_IDEALROLL`, the three velocities, the three punches, `SU_WEAPONFRAME`, `SU_ARMOR` and
  `SU_WEAPON`. `svc_clientdata` has, in order:
  - the bits as a short;
  - the view height, the ideal pitch and the ideal roll as chars;
  - each axis's punch then `velocity[i]/16`, as chars;
  - the weapon frame and the armour as bytes;
  - `SV_ModelIndex` of the weapon model as a short.

  Then comes the inventory, `svc_update_inv` (49) on `host_client->message`. With `send_all_v`,
  which it then clears, `sc1 = sc2 = 0xffffffff`. Otherwise a bit is set for each field that differs
  from `old_v`'s:
  - In `sc1`: `health`, `level`, `intelligence`, `wisdom`, `strength`, `dexterity`, `weapon`,
    `bluemana`, `greenmana`, `experience`, the fifteen `cnt_*` artifacts, `artifact_active`,
    `artifact_low`, `movetype`, `cameramode`, `hasted`, `inventory` and `rings_active`.
  - In `sc2`: `rings_low`, the four armours, the four rings, `haste_time`, `tome_time`, the eight
    puzzle pieces, `max_health`, `max_mana` and `flags`.

  `SC2_OBJ` and `SC2_OBJ2` are set for an objectives mask (H2-4.24) that differs from the client's.
  With neither, nothing is written; otherwise a byte saying which of the eight bytes of `sc1` and
  `sc2` are not 0, those bytes, then each field in its type:
  - `health` and `max_health` as shorts;
  - `experience` as a long;
  - `artifact_active`, `artifact_low`, `hasted`, `rings_active`, `rings_low`, `haste_time`,
    `tome_time` and `flags` as floats;
  - the puzzle pieces as strings;
  - `cameramode`'s entity value and all the rest as bytes.

  Then each objectives mask flagged is sent as a long, which the client keeps. Last, `old_v` takes
  the edict's fields. `Host_Spawn_f` writes the client data to the client's message, so the
  inventory follows it there. `Host_Map_f` starts a new game's objectives at 0, and the second mask
  at `0x80000000` `if (!coop.integer && deathmatch.integer)`.
- **H2-13.15** Hexen II's buffers are not Quake's: `sv.datagram`, `sv.reliable_datagram`,
  `sv.signon` and each client's own `datagram` hold `NET_MAXMESSAGE` (16384) bytes, a
  client's reliable message `MAX_MSGLEN` (20000, "for mission pack tibet2"), and
  `SV_SendClientDatagram` builds its datagram in a `NET_MAXMESSAGE` buffer. The builtins
  still check `MAX_DATAGRAM` (1024) before they write (H2-4.12).
- **H2-13.16** Hexen II's message builtins write, once the mock has taken the call: `sound` (8) is
  `SV_StartSound`. It writes, in order:
  - `svc_sound`;
  - a field mask with `SND_VOLUME`, `SND_ATTENUATION` and `SND_OVERFLOW` (1<<2), the last for a
    sound at or past `MAX_SOUNDS_OLD` (256), which is sent less 256;
  - the volume and attenuation bytes as flagged;
  - the short `(ent<<3) | channel`;
  - the sound's byte;
  - the entity's centre.

  `misc/null.wav`, in any case, is `SV_StopSound` instead. `StopSound` (106) is `svc_stopsound` (16)
  and the same short; `UpdateSoundPos` (105) `svc_sound_update_pos` (53), the short and the entity's
  centre. Three builtins write particles:
  - `particle2` (42) writes `svc_particle2` (34), the origin, `dmin` and `dmax` as six floats, the
    colour as a short, then the count and the effect bytes.
  - `particle3` (85) writes `svc_particle3` (38), with the box as three bytes.
  - `particle4` (86) writes `svc_particle4` (39), with the radius as a byte.

  Two more write to the datagram:
  - `rain_go` (80) writes `svc_raineffect` (21), the minimum's x and y and the maximum's z, the
    size, the direction's x and y truncated to ints and written as angles, then the colour and the
    count as shorts.
  - `particleexplosion` (81) writes `svc_particle_explosion` (45), the origin and the colour, then
    the radius and the counter as shorts.

  `doWhiteFlash` (104) is `svc_stufftext` of `"wf\n"` to the reliable datagram, and `plaque_draw(to,
  index)` (79) `svc_plaque` (44) and the index as a short to the buffer `to` names.
  `lightstylestatic` (5) sends `svc_lightstyle`, the style and its letter's string to each client
  once the server is active, as `lightstyle` does (BUILTIN-12.6). Under protocol 19 `ambientsound`
  (74) sends the sound's entry as a short, and `makestatic` (69) `svc_spawnstatic`, the model's
  entry as a short, the frame, colormap and skin, `(int)(scale*100.0)&255`, the drawflags and
  `(int)(abslight*255.0)&255` as bytes, then each axis's coordinate and angle.
- **H2-13.17** `SV_SendEffect` writes `svc_start_effect` (42), the slot, the type and the fields
  `SV_ParseEffect` stored (H2-7.2):
  - rain: its four vectors as coordinates, the colour and count as shorts and the wait as a float;
  - snow: its two vectors, the flags byte, the direction and the count byte;
  - a fountain: its position, three angles, the direction, the colour short and the count byte;
  - a quake: its origin and the radius float;
  - smoke: its origin, then the velocity, frame length and frame as floats;
  - the explosions, sparks, flashes, the rider's death and the teleporter's puffs: an origin alone;
  - a gravity well: its origin, the colour short and the lifetime float;
  - a teleporter body: its origin, then the velocity and skin floats;
  - a bone missile: its origin, then the velocity, angle and angular velocity floats;
  - a chunk: its origin, the type byte, the source velocity and the count byte.

  An effect that starts goes to the reliable datagram. With `sv_ce_scale` above 0, a kind that is
  tested goes instead to the datagram of each active client near enough. Near enough is within the
  kind's `TestDistance` times the scale of the effect's origin, compared as squared floats. The
  distances are 700 for a quake, 250 for the smoke, explosions, sparks and flashes, 350 for the
  teleporter's puffs and body, and 600 for the bone missiles and chunks. With `sv_ce_max_size` above
  0, a client whose datagram holds more than that many bytes is passed over. `SV_SendClientDatagram`
  writes the client's datagram after the server's when it fits, then empties it. `endeffect` of a
  taken slot sends `svc_end_effect` (43) and the slot to the reliable datagram. `Host_Spawn_f` sends
  every slot holding a type, an expired one too, after the stats, `SV_UpdateEffects
  (&host_client->message)`, never tested.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `H2_PROTOCOL_VERSION` | 19 | `engine/hexen2/protocol.h`, `PROTOCOL_RAVEN_112` |
| `H2_ENGINE_VERSION` | 1.29 | `engine/hexen2/quakedef.h`, `ENGINE_VERSION` |
| `H2_SVC_MIDI_NAME` | 36 | `engine/hexen2/protocol.h`, `svc_midi_name` |
| `H2_SVC_UPDATECLASS` | 37 | `engine/hexen2/protocol.h`, `svc_updateclass` |
| `H2_PROGS_V112_CRC` | 26905 | `engine/hexen2/progdefs.h`, `PROGS_V112_CRC` |
| `H2_MAX_PLAYER_CLASS` | 5 | `engine/hexen2/quakedef.h`, `MAX_PLAYER_CLASS` |
| `H2_SKILL_MAX` | 4 | `engine/hexen2/sv_main.c`, `SV_SpawnServer` |
| `H2_SVC_REFERENCE` | 47 | `engine/hexen2/protocol.h`, `svc_reference` |
| `H2_SVC_CLEAR_EDICTS` | 48 | `engine/hexen2/protocol.h`, `svc_clear_edicts` |
| `MAX_CLIENT_STATES` | 150 | `engine/hexen2/protocol.h` |
| `FRAME_TOO_LATE` | 6 | `engine/hexen2/protocol.h`, `MAX_FRAMES` + 1 |
| `CLEAR_LIMIT` | 2 | `engine/hexen2/protocol.h` |
| `CLIENT_FRAME_INIT`, `CLIENT_FRAME_RESET` | 255, 254 | `engine/hexen2/sv_main.c` |
| `CL_CLEARED_REFERENCE` | 199 | `engine/hexen2/cl_main.c`, `CL_ClearState` |
| `BASELINE_CLEAR_COUNT` | 99 | `engine/hexen2/sv_main.c`, `SV_CreateBaseline` |
| `FL_CLASS_DEPENDENT` | 2097152 | `engine/hexen2/server.h` |
| `H2_SVC_UPDATE_INV` | 49 | `engine/hexen2/protocol.h`, `svc_update_inv` |
| `H2_SU_IDEALROLL` | 1<<8 | `engine/hexen2/protocol.h` |
| `H2_DEATHMATCH_OBJECTIVES` | 0x80000000 | `engine/hexen2/host_cmd.c`, `Host_Map_f` |
| `H2_NET_MAXMESSAGE` | 16384 | `engine/hexen2/net.h`, `NET_MAXMESSAGE` |
| `H2_MAX_MSGLEN` | 20000 | `engine/hexen2/quakedef.h`, `MAX_MSGLEN` |
| `H2_SND_OVERFLOW` | 1<<2 | `engine/hexen2/protocol.h`, `SND_OVERFLOW` |
| `H2_MAX_SOUNDS_OLD` | 256 | `engine/hexen2/quakedef.h`, `MAX_SOUNDS_OLD` |
| `H2_SVC_STOPSOUND` | 16 | `engine/hexen2/protocol.h`, `svc_stopsound` |
| `H2_SVC_RAINEFFECT` | 21 | `engine/hexen2/protocol.h`, `svc_raineffect` |
| `H2_SVC_PARTICLE2`, `3`, `4` | 34, 38, 39 | `engine/hexen2/protocol.h` |
| `H2_SVC_START_EFFECT`, `H2_SVC_END_EFFECT` | 42, 43 | `engine/hexen2/protocol.h` |
| `H2_SVC_PLAQUE` | 44 | `engine/hexen2/protocol.h`, `svc_plaque` |
| `H2_SVC_PARTICLE_EXPLOSION` | 45 | `engine/hexen2/protocol.h`, `svc_particle_explosion` |
| `H2_SVC_SOUND_UPDATE_POS` | 53 | `engine/hexen2/protocol.h`, `svc_sound_update_pos` |

- **H2-13.18** `playerclass` typed at the console (`cmd_source == src_command`) reads its words as
  from a client (H2-13.6). It prints the same lines and refuses the same classes. A class taken does
  three things:
  - It sets `Cvar_SetValue ("_cl_playerclass", newClass)`.
  - It sets the progs' `cl_playerclass` too while the server is active (`if (sv.active &&
    sv_globals.cl_playerclass) *sv_globals.cl_playerclass = newClass;`).
  - It forwards the command to the server once connected (`if (cls.state == ca_connected)
    Cmd_ForwardToServer ();`), where the client keeps the class it has.

  So `playerclass 2` then `map demo1` begins the game as the Crusader: `CL_SignonReply` sends the
  new `_cl_playerclass` to a client `SV_ConnectClient` cleared. The setting is written as `%f`
  writes it. Source: sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03,
  `engine/hexen2/host_cmd.c`, `Host_Class_f`.
- **H2-13.19** Loading a progs with the `cl_playerclass` global, the mission pack's 1.12
  (H2-1.3), writes the class setting into it: `PR_LoadProgs` ends, outside `SERVERONLY`, with
  "`// set the cl_playerclass value after sv_globals has been created`" "`if
  (sv_globals.cl_playerclass) *sv_globals.cl_playerclass = cl_playerclass.value;`".
  `SV_SpawnServer` loads the progs before it reads the map's entities, so `worldspawn` sees
  the class: the mission pack's `world.hc` stops the map with "`You must choose a
  playerclass!`" when it is 0. A 1.11 progs has no such global, and nothing is written.

## H2-14 Monster movement and the world's builtins

**Source:** `engine/hexen2/sv_move.c`, `SV_CheckBottom`, `set_move_trace`, `SV_movestep`,
`SV_StepDirection`, `SV_MoveToGoal`; `engine/h2shared/pr_cmds.c`, `PR_SetTrace`,
`PF_traceline`, `PF_tracearea`, `PF_walkmove`, `PF_movestep`, `PF_aim`; `engine/hexen2/server.h`,
`FL_HUNTFACE`, `FL_NOZ`, `FL_SET_TRACE`, `DAMAGE_YES`; `engine/h2shared/cvar.c`, `Cvar_Set`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`). Everything else is Quake's
(MOVE-1 to MOVE-6, WORLD-8). A world running Hexen II's progs (H2-1.1) moves its monsters and
traces for its builtins this way.

### Behaviour

- **H2-14.1** Several traces run with the moving entity's `hull` set to 0 and put back after,
  `save_hull = ent->v.hull; ent->v.hull = 0;` ... `ent->v.hull = save_hull;`, so the world is
  clipped with the hull the trace's own box picks (H2-11.2), not the entity's: `SV_CheckBottom`'s
  middle and corner traces (`//temp hack so it HullForEntity doesn't calculate the wrong offset`),
  `PF_traceline`'s for `ent`, `PF_tracearea`'s for `forent`, and both of `PF_aim`'s for `ent`.
  `PF_droptofloor`'s and `SV_movestep`'s traces keep the entity's hull.
- **H2-14.2** `SV_movestep (ent, move, relink, noenemy, set_trace)`: a flying or swimming
  monster skips the step only when it has neither `FL_HUNTFACE` nor `FL_NOZ`,
  `((int)ent->v.flags & (FL_SWIM|FL_FLY)) && !((int)ent->v.flags & FL_HUNTFACE) && !((int)ent->v.flags & FL_NOZ)`;
  one with either walks as a ground monster (MOVE-2.2). Its bend toward the enemy (MOVE-2.1) is
  made only when `!noenemy`, and its `FL_HUNTFACE` term, `dz += ...view_ofs[2]`, never runs,
  as the condition above excludes it (`// This is utterly broken`). Before the trace, a
  swimmer whose new origin is out of water, `SV_PointContents(neworg) == CONTENTS_EMPTY`, keeps
  its height, `neworg[2] = ent->v.origin[2]`, and fails when that trace stops short or ends out
  of water: `if (trace.fraction < 1 || SV_PointContents(trace.endpos) == CONTENTS_EMPTY) return false;`.
  A trace that goes the whole way then moves it, with no test of the water at its end. The
  second try is made only when `!noenemy` and the enemy is not the world:
  `if (noenemy || enemy == sv.edicts) break;`.
- **H2-14.3** With `set_trace`, every trace of `SV_movestep` writes the trace globals as
  `PF_traceline` does (`set_move_trace`, `PR_SetTrace`): `trace_allsolid`, `trace_startsolid`,
  `trace_fraction`, `trace_inwater`, `trace_inopen`, `trace_endpos`, `trace_plane_normal`,
  `trace_plane_dist`, and `trace_ent`, the world when the trace hit none. `set_trace` is a
  `qboolean`, an int made from the float argument, so a value between -1 and 1 is false.
- **H2-14.4** `SV_StepDirection` passes `noenemy` false and `set_trace` true exactly when the
  monster has `FL_SET_TRACE`, `// Trace will always be set for this monster (pentacles)`.
- **H2-14.5** `SV_MoveToGoal` first clears `trace_plane_normal`,
  `VectorClear(*sv_globals.trace_plane_normal);`. It returns a float, where Quake leaves the return
  as it was. It returns 0 in two cases:
  - The monster is not on the ground, flying or swimming.
  - Its enemy is not the world and the goal is close enough (MOVE-5.2).

  Otherwise it steps toward its `ideal_yaw` before drawing: a step that fails takes `SV_NewChaseDir`
  (MOVE-4) and returns 0 with no `rand()` drawn; one that is taken draws one `rand()`, takes
  `SV_NewChaseDir` when `(rand() & 3) == 1`, and returns 1. Quake draws first and steps only when
  the draw is not 1 (MOVE-5.3).
- **H2-14.6** `walkmove(yaw, dist, set_trace)` (32) reads a third argument and steps with
  `SV_movestep(ent, move, true, true, set_trace)`: relinked, with no bend toward the enemy.
  `movestep(x, y, z, set_trace)` (82) steps `self` by the vector with
  `SV_movestep (ent, v, false, true, set_trace)`, not relinked and with no bend, and returns
  the result as an int (H2-4.29). `walkmove` returns 0 for a monster not on the ground, flying
  or swimming, as Quake's does (WORLD-8.6); `movestep` does not test it. Both put `self` back
  after.
- **H2-14.7** `tracearea(v1, v2, mins, maxs, nomonsters, forent)` (33) traces the box from `v1`
  to `v2` with `SV_Move (v1, mins, maxs, v2, nomonsters, ent)` and writes the trace globals
  (H2-14.3); `nomonsters` is the move's kind, `MOVE_WATER` and `MOVE_PHASE` included (H2-11.6).
- **H2-14.8** `aim(ent, shot_org, speed)` (44) reads the shot's origin as its second argument and
  never reads `speed`: the traces start 20 above `shot_org`, not above `ent`'s origin. It aims
  at entities whose `takedamage` is `DAMAGE_YES`, 1, where Quake's is `DAMAGE_AIM`, 2, and
  tests `teamplay.integer`, the setting truncated to an int, where Quake tests the float. The
  chosen target is aimed at its middle height, `hold_org[2] = bestent->v.origin[2] + (0.5 * bestent->v.maxs[2])`
  (a `double` sum stored in a float), from `shot_org`: `VectorSubtract (hold_org,shot_org,dir)`.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `FL_HUNTFACE` | 65536 | `engine/hexen2/server.h` |
| `FL_NOZ` | 131072 | `engine/hexen2/server.h` |
| `FL_SET_TRACE` | 262144 | `engine/hexen2/server.h` |
| `H2_DAMAGE_YES` | 1 | `engine/hexen2/server.h`, `DAMAGE_YES` |
| `H2_TRACEAREA` | 33 | `engine/h2shared/pr_cmds.c`, `pr_builtin` |
| `H2_MOVESTEP` | 82 | `engine/h2shared/pr_cmds.c`, `pr_builtin` |

## H2-15 Saved effects

**Source:** `engine/hexen2/sv_effect.c`, `SV_ClearEffects`, `SV_SaveEffects`, `SV_LoadEffects`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`); ISO/IEC 9899:TC3 (WG14 N1256,
<https://port70.net/~nsz/c/c99/n1256.html>), 7.19.6.2, `fscanf`. A level's saved state
(H2-16) holds the effect slots (H2-7.1) as text, between the light styles and the globals.

### Behaviour

- **H2-15.1** `SV_SaveEffects` writes `fprintf(FH, "Effects: %d\n", count)`, the count of
  slots whose type is not 0, then for each such slot in order
  `fprintf(FH, "Effect: %d %d %f: ", idx, sv.Effects[idx].type, sv.Effects[idx].expire_time)`
  and the type's fields (H2-15.2). A slot whose type has no case stops the save,
  `Host_Error ("%s: bad type", __thisfunc__)`.
- **H2-15.2** The fields are each `%f`, `%d` or `%u` followed by a space, except where this
  says otherwise:
  - rain (1): `min_org`, `max_org`, `e_size` and `dir`, `color` and `count` as `%d`, and
    `wait` ended by a line end;
  - snow (43): `min_org`, `max_org`, `flags` as `%d`, `dir`, and `count` as `%d` with no
    line end (`O.S: a linefeed is missing here. not adding it so as not to break existing
    saves.`);
  - a fountain (2): `pos`, `angle`, `movedir`, `color` as `%d`, and `cnt` as `%d` ended by a
    line end;
  - a quake (3): `origin`, and `radius` ended by a line end;
  - the smoke kinds (4, 20 to 23, 26, 27, 35, 37, 42, 46, 59, 60, 62): `origin` and
    `velocity`; then, `if (sv_protocol > PROTOCOL_RAVEN_111)`, so under protocol 19,
    `framelength` and `frame` ended by a line end (otherwise `framelength` alone, "save it in
    1.11 style");
  - the explosions, sparks and flashes (5 to 9, 11, 15 to 17, 19, 24, 25, 28 to 34, 36, 45,
    47 to 54, 56 to 58, 61), the flashes 10, 12, 13 and 14, the rider's death
    (18), the teleporter's puffs (38) and the teleporter's body (39): `origin`, its last
    component ended by a line end; the body's velocity and skin are not written;
  - a gravity well (44): `origin[0]` and `origin[1]` with spaces, then
    `fprintf(FH, "%f", ...origin[2])`, `fprintf(FH, "%d", ...color)` and
    `fprintf(FH, "%f\n", ...lifetime)`, with nothing between them;
  - the bone missiles (40, 41): `origin`, `velocity`, `angle` and `avelocity`, with no line
    end;
  - a chunk (55): `origin`, `type` as `%u`, `srcVel`, and `numChunks` as `%u`, with no line
    end.
- **H2-15.3** `SV_LoadEffects` first clears every slot, `SV_ClearEffects`. It reads the count,
  `fscanf(FH, "Effects: %d\n", &Total)`, then for each effect `fscanf(FH, "Effect: %d ",
  &idx)`, `fscanf(FH, "%d %f: ", &sv.Effects[idx].type, &sv.Effects[idx].expire_time)` and
  the fields of the type it now holds, with the directives H2-15.2 writes them with: `%f `,
  `%d ` or `%u ` for each, and `\n` where a line end is written; a gravity well's
  `%f`, `%d` and `%f\n` as written; a chunk's two `%u` stored as `u & 0xff`. An effect read
  sets its slot's type, expiry and fields; a later effect naming the same slot replaces it.
  The teleporter's body reads only its origin, so its velocity and skin are 0. (C keeps the
  union's bytes of an earlier effect in the slot, which only a file naming one slot twice
  reaches; QuakeC Studio clears them.)
- **H2-15.4** A smoke kind reads `framelength` with `%f` and then one byte, `fgetc`. A line end,
  `'\n'` or `'\r'`, is the 1.11 layout: the frame is 0 and every line end after it is passed
  over. Any other byte, the end of the file included, is followed by
  `fscanf(FH, " %f\n", &...frame)`, so that byte is lost and the frame is read after it.
- **H2-15.5** The load stops with `Host_Error`:
  - `"Error while loading effects."` when the count, an index, or any field does not read,
    `err += fscanf(...) != 1; ... if (err) goto fail;`; a type or expiry that does not read
    counts too;
  - `"%s: bad numeffects"` for a count below 0 or above `MAX_EFFECTS` (256);
  - `"%s: bad index"` for an index outside 0 to 255;
  - `"%s: bad type"` for a type with no case, the `default:` of the switch, which is reached
    before the header's error is looked at. A type that does not read leaves the slot's
    type as it was, 0 after the clear.

  A gravity well never reads back as written: `%f` reads `origin[2]` on into the colour's
  digits and stops at the lifetime's point, `3.00000052.000000` reading `3.00000052`, and
  `%d` then fails on the point, stopping the load. With a negative colour, `%f` stops at its
  sign, `%d` reads the colour and the lifetime's whole part (`-5` and `2` as `-52`), and the
  lifetime reads `.000000`, 0.
- **H2-15.6** `fscanf`, N1256 7.19.6.2, is read as written:
  - "A directive composed of white-space character(s) is executed by reading input up to the
    first non-white-space character (which remains unread), or until no more characters can
    be read." White space is `isspace`'s six bytes.
  - "A directive that is an ordinary multibyte character is executed by reading the next
    characters of the stream. If any of those characters differ from the ones composing the
    directive, the directive fails and the differing and subsequent characters remain
    unread."
  - For a conversion, "Input white-space characters (as specified by the isspace function)
    are skipped", then "An input item is defined as the longest sequence of input characters
    which does not exceed any specified field width and which is, or is a prefix of, a
    matching input sequence. The first character, if any, after the input item remains
    unread. If the length of the input item is zero, the execution of the directive fails";
    and "If the input item is not a matching sequence, the execution of the directive
    fails". So `1e+`, `0x`, `in` and `nan(` are read and fail.
  - `d` "Matches an optionally signed decimal integer, whose format is the same as expected
    for the subject sequence of the strtol function with the value 10 for the base
    argument"; `i` the same "with the value 0 for the base argument" (`0x` hexadecimal, a
    leading `0` octal); `u` "the strtoul function with the value 10"; `f` "Matches an
    optionally signed floating-point number, infinity, or NaN, whose format is the same as
    expected for the subject sequence of the strtod function", stored in a `float`, a
    decimal number rounded once to the nearest `float`; `s` the bytes up to white space.
  - A failed directive ends the call, and the call's result is the count of conversions
    stored, so `fscanf(f, "%d %f: ", ...)` is 2 whether or not the `:` follows.
  - "if the result of the conversion cannot be represented in the object, the behavior is
    undefined": QuakeC Studio saturates `%d` and `%i` at the `int` range and takes `%u`
    modulo 2^32, as `strtoul` negates a negative number in the unsigned type. A hexadecimal
    `%f` is rounded to the nearest `double` and then to the nearest `float`.
  - `printf`'s `%f` writes six decimals; infinities as `inf` and `-inf`, NaNs as `nan` and
    `-nan`.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `PROTOCOL_RAVEN_111` | 18 | `engine/hexen2/protocol.h` |

## H2-16 Level states

**Source:** `engine/hexen2/host_cmd.c`, `Host_SavegameComment`, `SaveGamestate`,
`RestoreClients`, `LoadGamestate`; `engine/hexen2/sv_main.c`, `SV_SpawnServer`;
`engine/h2shared/pr_edict.c`, `ED_Write`, `NUM_FOR_EDICT`, `PR_UglyValueString`,
`ED_ParseEdict` (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`). Hexen II's
levels are grouped in units: leaving a level for another of its unit writes the level's state,
`<map>.gip`, and returning reads it back, so the level is as it was left. The text is read with
`fscanf` as H2-15.6 states it.

### Behaviour

- **H2-16.1** A level has a start spot, `sv.startspot`, which `SV_SpawnServer` copies from its
  argument, `if (startspot) q_strlcpy(sv.startspot, startspot, sizeof(sv.startspot));`, and
  gives the progs, `*sv_globals.startspot = PR_SetEngineString(sv.startspot);`: empty when no
  spot is named. A level state's globals are read over it, and then it is put back, `// Need
  to restore this`.
- **H2-16.2** `SaveGamestate (ClientsOnly)` writes `fprintf (f, "%i\n", SAVEGAME_VERSION)` (5). For
  a level it then writes:
  - the comment, the skill `%f`, `sv.name` and `sv.time` `%f`, each on its own line;
  - the 64 light styles (`m` for none);
  - the effects (H2-15) and `-1`;
  - the globals, `ED_WriteGlobals`.

  Then, for each edict from 1 to `sv.num_edicts - 1`, it writes the edict's number `%i\n` and
  `ED_Write`. An edict whose `flags` has `FL_ARCHIVE_OVERRIDE` (1048576) is not written. The
  clients' state, `clients.gip`, is the version and edicts 1 to `svs.maxclients`, each written only
  when its client is active: `host_client` steps once for each edict that is not passed over by the
  flag, so it pairs the edicts with the clients only when no edict before the last has the flag. The
  comment, `Host_SavegameComment`, is 39 characters:
  - The level's name comes first, at most 20 bytes, with each `\n` and `\r` made a space.
  - The date starts at the 21st character. `Sys_DateTimeString` gives it, with its seconds cut off
    (`temp[16] = '\0'`, `MM/DD/YYYY HH:MM`).
  - The rest is spaces.

  Every space is then made `_`.
- **H2-16.3** Hexen II's `ED_Write` writes `{`, and for an edict that is not free each field
  but the first whose slots are not all 0 as `"name" "value"`, then `}`. It passes over a
  field whose name ends in `_` and a letter from `x` to `z` (`name[j-1] == '_' && name[j] >=
  'x' && name[j] <= 'z'`), not every name with `_` second from the end as Quake's does, and
  writes no `alpha` of its own. While it writes, `RemoveBadReferences` is set, and
  `NUM_FOR_EDICT` gives an entity value 0 `if (e->free && RemoveBadReferences)`; at any time
  it gives 0 for an edict at or past `sv.num_edicts`, `if (b < 0 || b >= sv.num_edicts) {
  ... return 0; }`. So a global naming a freed edict keeps its number. `PR_UglyValueString`
  writes into `static char line[512]` with `q_snprintf`, so a value is cut to 511 bytes.
- **H2-16.4** `LoadGamestate (level, startspot, ClientsMode)` reads `%i\n` the version; one that
  does not read fails the load, one other than 5 stops it, `"Savegame is version %i, not %i"`. A
  level's state then reads the comment `%s\n`, the skill `%f\n`, the map `%s\n` and the time `%f\n`,
  sets `skill`, spawns the map with the start spot, and reads the 64 styles `%s\n` and the effects.
  QuakeC Studio reads the header before the map spawns and stops there when a field does not read.
  id's reads on, spawns the map and stops after the styles (`if (err) { fail: ... Host_Error ("%s:
  The game could not be loaded properly!", ...)`). The same file fails with the same error either
  way. Then, `while (!feof(f))`, it reads a number with `%i\n` and a block up to and including `}`
  or a 0 byte. These end the file or stop the load:
  - A block of 32767 bytes or more stops the load, `"Loadgame buffer overflow"`.
  - A block with no token ends the file.
  - A number that did not read fails the load.
  - A block whose first token is not `{` stops the load, `"First token isn't a brace"`.

  Block `-1` is the globals (H2-16.1). Any other number names an edict, `EDICT_NUM`. One outside the
  array stops the load (`"%s: bad number %i"`). The edict is made used, `ent->free = false;`, and
  cleared unless it is the world. `ED_ParseEdict` then reads it. A block with no pair frees the
  edict again, `if (!init) ent->free = true;`. Only the flag changes: its `freetime` and links stay
  as they were. `ClientsMode` 1, 2 and 3 set its `stats_restored`. An edict not free grows
  `sv.num_edicts` to one past it, is linked, and when it has a `modelindex` and a `model` its
  `modelindex` is found again from the model, `SV_ModelIndex`. What comes after the edicts depends
  on the mode:
  - Mode 0 (`changelevel2`) sets `sv.time` to the time read, pauses the server, sets `serverflags`
    from `svs.serverflags` and restores the clients.
  - Mode 2 (`load`) sets the time.
  - Mode 3 (`restart restore`) sets the time and `serverflags`, then restores the clients.
- **H2-16.5** `RestoreClients (ClientsMode)` reads `clients.gip`, `LoadGamestate(NULL, NULL, 1)`:
  its version and edicts alone. Then, for each active client:
  - Its edict's `team` is `(host_client->colors & 15) + 1`, `netname` the client's name and
    `playerclass` the client's.
  - The parms come from its spawn parms.
  - `time` and `self` are set.
  - `OFS_PARM0` is the time since the level was left, `sv.time - old_svtime`, or 0 for mode 3.
  - `ClientReEnter` runs.

  It then writes the clients again, `SaveGamestate (true)`.
- **H2-16.6** Hexen II's `changelevel` and `changelevel2` print their use with fewer than two words,
  `"changelevel <levelname> : continue game on a new level\n"` and `"changelevel2 <levelname> :
  continue game on a new level in the unit\n"`. Otherwise the map is the second word and the start
  spot the third. With two words there is no start spot (`if (Cmd_Argc() == 2) startspot = NULL;`).
  Any later word is not read. `restart` with exactly the word `restore`, in any case (`Cmd_Argc() ==
  2 && q_strcasecmp(Cmd_Argv(1),"restore") == 0`), restores the level from its kept state,
  `LoadGamestate(mapname, startspot, 3)`; any other `restart` spawns the map again with its start
  spot. `changelevel2` is Hexen II's alone.
- **H2-16.7** The level states live in the user directory between levels, the hub:
  `Host_Changelevel2_f` saves the spawn parms (`SV_SaveSpawnparms`, which in Hexen II keeps only
  `serverflags`), sets `old_svtime = sv.time;`, writes the level, `SaveGamestate(false)`, and then
  tries `LoadGamestate(level, startspot, 0)`; with no `<level>.gip` it spawns the map and runs
  `RestoreClients (0)`. `SV_SpawnServer` first writes `clients.gip`, `if (svs.changelevel_issued)
  SaveGamestate(true);`, so the clients are kept only when the progs' `changelevel` builtin asked
  for the change, not for one typed at the console. `restart restore` with no `<map>.gip` spawns the
  map and runs `RestoreClients (0)`. `RestoreClients` with no `clients.gip` does nothing, `if
  (LoadGamestate(NULL, NULL, 1) != 0) return;`. `Host_RemoveGIPFiles` empties the hub when the host
  starts, when a connected client disconnects (`CL_Disconnect`, which `map` runs first), when a game
  is loaded and for a new game from the menu. A client whose edict was restored keeps it when it
  spawns, under `deathmatch` 0 (H2-13.3). QuakeC Studio restores each client as it enters, before
  its spawn. The client's own edict is read from `clients.gip`, its `ClientReEnter` runs and the
  clients are written again. With the one client of a single player game this is `RestoreClients` as
  written. Each further local player is restored from the `clients.gip` the level was arrived with,
  where id's restores every active client in one call.
- **H2-16.8** A saved game is a directory in the user directory. `Host_Savegame_f` refuses a name
  that starts with `.` or has `..` (`"Invalid save name.\n"`), with the refusals of PHYS-10.5; it
  writes the level, `SaveGamestate (false)`, removes the directory's `.gip` files and `clients.gip`,
  copies every `.gip` file, and writes `info.dat`: `%i` the version, the comment, the first client's
  16 spawn parms `%f`, `%d` `current_skill`, the map, `%f` the time, `%d` `svs.maxclients`, `%f`
  each of `deathmatch`, `coop`, `teamplay`, `randomclass` and `_cl_playerclass`, and `%u`
  `info_mask` and `info_mask2`, a line each. `Host_Loadgame_f` empties the hub and reads `info.dat`
  with the same directives. The skill is read with `%f`, `current_skill = (int)(tempf + 0.1);`, "so
  we can load 1.06 save files". `deathmatch`, `coop`, `teamplay` and `randomclass` are set to 0.
  Then each of the five settings read is set when it is not below 0, `if (tempf >= 0)`. A mask that
  does not read keeps its value, and fails the load only `if (gameflags & GAME_PORTALS)`. Any other
  field that does not read fails it, `"The game could not be loaded properly!"`. The load then goes
  on in this order, so the client enters with no spawn function:
  - The `.gip` files are copied to the hub.
  - `LoadGamestate(mapname, NULL, 2)` runs. A missing `<map>.gip` stops it.
  - `SV_SaveSpawnparms ()` runs.
  - `_cl_playerclass` and the progs' `cl_playerclass` are set to edict 1's `playerclass`.
  - The server is paused and the game marked loaded.

  `info_mask` and `info_mask2` are host globals: `Host_Map_f` sets them (H2-13.14) and a level
  change keeps them. QuakeC Studio reads every field before it sets any, so a load that fails
  changes no setting, and keeps the host's player count, as a saved game is only written with one
  (`if (svs.maxclients != 1)`).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `SAVEGAME_VERSION` | 5 | `engine/hexen2/quakedef.h` |
| `SAVEGAME_COMMENT_LENGTH` | 39 | `engine/hexen2/quakedef.h` |
| `FL_ARCHIVE_OVERRIDE` | 1048576 | `engine/hexen2/server.h` |

## H2-17 The player's moves

**Source:** `engine/hexen2/sv_user.c`, `SV_ClientThink`, `SV_NoclipMove`, `SV_FlightMove`,
`SV_WaterMove`, `SV_UserFriction`, `SV_ReadClientMove`, `SV_ReadClientMessage`;
`engine/hexen2/cl_input.c`, `CL_SendMove`; `engine/hexen2/r_main.c`, `R_DrawViewModel`;
`engine/h2shared/msg_io.c`, `MSG_WriteAngle`, `MSG_ReadAngle`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`). Hexen II moves the player as
Quake does (PHYS-9) but for the differences below.

### Behaviour

- **H2-17.1** `SV_ClientThink` picks the move in this order: `if (sv_player->v.movetype ==
  MOVETYPE_NOCLIP && sv_altnoclip.integer)` the alternate noclip move (H2-17.2); else `if
  ((sv_player->v.waterlevel >= 2) && (sv_player->v.movetype != MOVETYPE_NOCLIP))` the water
  move; `else if (sv_player->v.movetype == MOVETYPE_FLY)` the flight move (H2-17.3); else the
  air move of PHYS-9.4, which also moves the old noclip ("old noclip still handled in
  SV_AirMove()"). `sv_altnoclip` is declared `"1"`, so the alternate noclip is the default.
- **H2-17.2** `SV_NoclipMove`, "alternate q2-style noclip from Fitzquake", sets the velocity
  outright: each axis `forward[i]*cmd.forwardmove + right[i]*cmd.sidemove` from the view
  angles, then `velocity[2] += cmd.upmove*2; // doubled to match running speed`; a velocity
  longer than `sv_maxspeed` is normalized and scaled to it.
- **H2-17.3** `SV_FlightMove`, "just the same as SV_WaterMove but with a few changes to make
  it flight": the wish is `forward[i]*cmd.forwardmove + right[i]*cmd.sidemove +
  up[i]*cmd.upmove`, held to `sv_maxspeed`, with no drift toward the bottom and no scale of the
  wished speed; the water friction and the acceleration follow as in the water move. Its
  `cl.nodrift = false; cl.driftmove = 0;` is the local client's view drift, which the server
  does not model.
- **H2-17.4** `SV_WaterMove` scales the wished speed by the player's class, "Paladin Special
  Ability #1 - unrestricted movement in water": `if (sv_player->v.playerclass ==
  CLASS_DEMON)` by 0.5; `else if (sv_player->v.playerclass != CLASS_PALADIN)` by 0.7; else
  by `level`: 1 by 0.75, 2 by 0.80, 3 or 4 by 0.85, 5 or 6 by 0.90, 7 or 8 by 0.95, and any
  other level not at all. The comparisons are exact.
- **H2-17.5** `SV_UserFriction` traces the edge ahead with the player's `hull` set to 0 and
  put back after, and multiplies the friction by the player's `friction` field,
  `sv_friction.value*sv_player->v.friction` (and `edgefriction` over a drop). "Hexen II v1.11
  progs doesn't initialize the friction properly (always 0)", so with `USE_AOT_FRICTION` 0,
  the build's setting, `if (progs->crc != PROGS_V112_CRC) sv_player->v.friction = 1.0f;`
  first.
- **H2-17.6** `SV_ReadClientMove` reads the move's third button as the crouch: `if (bits &
  4)` sets `FL2_CROUCHED` in `flags2`, else clears it, read as an integer; then the impulse as
  Quake's, then `host_client->edict->v.light_level = MSG_ReadByte ();`, the light at the
  player as the client draws it. `clc_inv_select` sets `v.inventory = MSG_ReadByte()`; it is
  sent once when the player selects, so a move that has none leaves `inventory` as it is.
- **H2-17.7** The client's `CL_InitInput` adds `+crouch` and `-crouch` to Quake's buttons,
  Hexen II's alone. `IN_CrouchDown` holds the button only "`if (Key_GetDest() == key_game)`";
  `IN_CrouchUp` lets it go wherever the keys go. `CL_SendMove` sets "`if (in_crouch.state & 1)
  bits |= 4;`", the button held, its press not cleared as the attack's and the jump's are.
- **H2-17.8** The light level the move carries is `cl.light_level`: `CL_SendMove` sets
  "`cmd->lightlevel = cl.light_level;`". The software renderer's `R_DrawViewModel` measures it each
  frame at the view model, after "`if (!currententity->model) return;`" and before it decides
  whether to draw the model, so a frame with no view model keeps the last level: `j = R_LightPoint
  (currententity->origin);` raised to 24 ("`if (j < 24) j = 24; // always give some light on gun`")
  is the `int` `r_viewlighting.ambientlight`. Each dynamic light with a radius that has not died
  (`if (!dl->radius) continue; if (dl->die < cl.time) continue;`) adds to the light:
  - A positive radius adds "`add = dl->radius - VectorLengthFast(dist);`" when that is above 0.
  - A negative radius adds "`add = VectorLengthFast(dist) + dl->radius;`" when that is below 0.

  `VectorLengthFast` is `Q_sqrt`'s estimate (H2-19.11). Each `ambientlight += add` stores the float
  sum back in the `int`. The loop runs "`if (r_dynamic.integer)`", registered "`{"r_dynamic", "1",
  CVAR_NONE}`"; this host has no `r_dynamic` and always adds them, as that default does. The styles
  are H2-22.12's. The sum is kept within 0 and 128 and becomes `cl.light_level =
  r_viewlighting.ambientlight;`. The monsters' QuakeC reads it as the player's `light_level`
  (H2-17.6) to judge whether they can see the player, so a client that sends 0 is invisible to them
  until it attacks. It is measured only on a frame that is drawn, so a headless host that draws no
  frame sends the last level it measured, 0 before its first. Quake's client has no light level.
- **H2-17.9** `CL_SendMove` sends each view angle with "`MSG_WriteAngle (&buf, cl.viewangles[i]);`".
  This is Hexen II's `MSG_WriteAngle` of H2-13.1, which rounds to the nearest of 256 steps
  ("`LordHavoc: round to nearest value, rather than rounding toward zero`"). `SV_ReadClientMove`
  reads each back as "`MSG_ReadChar() * (360.0f/256.0f)`" into `v_angle`. Quake's move cuts the
  angle to whole degrees, then to the step below (PHYS-9.6). Hexen II's 6.6 degrees arrive as
  7.03125.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `FL2_CROUCHED` | 4096 | `engine/hexen2/server.h` |
| `CLASS_PALADIN` | 1 | `engine/hexen2/quakedef.h` |
| `CLASS_DEMON` | 5 | `engine/hexen2/quakedef.h` |
| `sv_altnoclip` | `"1"` | `engine/hexen2/sv_user.c` |

## H2-18 The client's messages

**Sources**, in sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`:

- `engine/hexen2/cl_parse.c`: `CL_EntityNum`, `CL_ParseStartSoundPacket`, `CL_ParseServerInfo`,
  `CL_ParseUpdate`, `CL_ParseUpdate2`, `CL_ParseBaseline`, `CL_ParseClientdata`, `CL_ParseStatic`,
  `CL_ParseStaticSound`, `CL_Plaque`, `CL_ParticleExplosion`, `CL_ParseRainEffect`,
  `CL_ParseServerMessage`.
- `engine/hexen2/cl_main.c`: `CL_ClearState`.
- `engine/hexen2/cl_inlude.c`: `CL_SetupIntermission`.
- `engine/hexen2/cl_effect.c`: `CL_ClearEffects`, `CL_ParseEffect`, `CL_EndEffect`.
- `engine/hexen2/cl_tent.c`: `CL_ParseTEnt`, `ParseStream`, `NewStream`.
- `engine/hexen2/r_part.c`: `R_ParseParticleEffect`, `R_ParseParticleEffect2`,
  `R_ParseParticleEffect3`, `R_ParseParticleEffect4`.
- `engine/hexen2/view.c`: `V_ParseDamage`.
- `engine/h2shared/msg_io.c`: `MSG_ReadString`, `MSG_ReadCoord`, `MSG_ReadAngle`.
- `engine/hexen2/protocol.h`, `engine/hexen2/quakedef.h` and `engine/hexen2/client.h`.

Hexen II's client reads protocol 19's messages (H2-13) into Quake's client state (CLIENT-1 to
CLIENT-4) and the state below; what it draws from them is not in this section.

### Behaviour

- **H2-18.1** `CL_ParseServerMessage` reads commands until the end of the message, a byte
  with its high bit set being an entity update (H2-18.3). `MSG_ReadString` reads with
  `MSG_ReadByte` and stops `if (c == -1 || c == 0)`, so a byte 255 is text, unlike Quake's
  (CLIENT-1.9). `MSG_ReadCoord` is `MSG_ReadShort() * (1.0f/8.0f)` and `MSG_ReadAngle`
  `MSG_ReadChar() * (360.0f/256.0f)`, which give Quake's values. `svc_version` accepts 18,
  19 and 20 and prints `"Server using protocol %i\n"`; any other is `Host_Error ("%s: Server
  is protocol %i instead of %i or %i", ...)`. The cases of `svc_finale`, `svc_cutscene` and
  `svc_sellscreen` are commented out, so those commands are `Illegible server message`, as is
  any number the switch does not name. `svc_toggle_statbar` reads nothing. `svc_mod_name` and
  `svc_skybox` read a string and drop it ("Ignored server msg"). `svc_damage` is Quake's
  (VIEW-4.4). `CL_ParseUpdate2`, the update read without effect, runs only `if (packet_loss)`,
  which the function sets only to `false`, so it never runs.
- **H2-18.2** `CL_ParseServerInfo` clears the client, then reads the protocol as a long: one
  not 18, 19 or 20 prints `"\nServer returned version %i, not %i or %i\n"` with 19 and 20 and
  reads no more of the serverinfo, and no error follows. `cl_protocol` and `sv_kingofhill` are
  not `cl`'s, so the clear keeps them. A count of clients below 1 or above 16 prints `"Bad
  maxclients (%d) from server\n"` and reads no more. After the game type, `if (cl.gametype ==
  GAME_DEATHMATCH && cl_protocol > PROTOCOL_RAVEN_111)` the king of the hill follows as a
  short. Each precache list stops at an empty name; reaching `MAX_MODELS` or `MAX_SOUNDS`,
  512, with the first name counted as 1 prints `"Server sent too many model precaches\n"` or
  `"... sound precaches\n"` and reads no more. A model the client cannot find is `Host_Error
  ("Model %s not found")`.
- **H2-18.3** `CL_ParseUpdate (bits)` reads `U_MOREBITS`' byte into bits 8 to 15 and then
  `U_MOREBITS2`' into bits 16 to 23, then the entity, a short with `U_LONGENTITY`, else a byte, at
  most `MAX_EDICTS`, 600, and sets its baseline's `BE_ON`. The reference is the entity's entry in
  frame 0 among its `count` entries, else one built from its baseline. While a frame is being built
  (`cl.need_build`), a copy of the reference is kept in frame 1's next entry, with each field read
  over it; a frame never holds more than `MAX_CLIENT_STATES`, 150. With `U_CLEAR_ENT` the entity and
  the reference are zeroed, the reference keeping the number; that also clears `BE_ON` and the
  baseline. A field without its bit comes from the reference, not the baseline. The model is a
  short, and 512 or more is a `Host_Error`. A model that is not the entity's present one takes a
  random sync for `ST_RAND`. A missing model forces the link, `// hack to make null model players
  work`. Two slots without a model are both the null pointer, so moving between them is no change.
  `U_FRAME` reads the frame. `U_COLORMAP` reads the colormap byte, which the client keeps as
  `colorshade`: 0 draws a player's entity, 1 to `maxclients`, in its player's colours and any other
  in the palette's; any other value draws in `globalcolormap`. `U_SKIN` reads the skin and then
  `drawflags`; `U_EFFECTS` the effects; the origins and angles as Quake's; `U_SCALE` the scale and
  then `abslight`. `U_NOLERP`, Quake's `U_STEP`, forces the link. A slot whose `msgtime` is not
  exactly the previous message's time is linked outright, as Quake's (CLIENT-2.2).
- **H2-18.4** `CL_ParseClientdata (bits)`, after `svc_clientdata`'s short, reads each field only
  when its bit is set and leaves the rest as they were ("`//rjr else ...`"). The view height, the
  ideal pitch and `SU_IDEALROLL`'s ideal roll are chars, as are each axis's punch and its velocity
  times 16. Its `if (bits & SU_ITEMS)` is commented out, so `if (cl.items != i)` reads the loop's
  `i`, 3: the first time, bits 0 and 1 take their flash time and `cl.items` becomes 3. `SU_ONGROUND`
  and `SU_INWATER` are the footing; then `SU_WEAPONFRAME` and `SU_ARMOR` read bytes and `SU_WEAPON`
  a short. Nothing else follows.
- **H2-18.5** `CL_ParseBaseline` reads the model as a short, then the frame, the colormap,
  the skin, the scale, the draw flags and the absolute light as bytes, then each axis's
  origin and angle. `svc_spawnbaseline` reads it for `CL_EntityNum` of its short.
  `CL_ParseStatic` refuses a static entity past `MAX_STATIC_ENTITIES`, 256, with `Host_Error
  ("Too many static entities")`, and draws one as its baseline in the palette's colours.
- **H2-18.6** `CL_ParseStartSoundPacket` reads the field mask, the volume with
  `SND_VOLUME`, else 255, the attenuation over 64 with `SND_ATTENUATION`, else 1.0, then the
  channel as a short and the sound as a byte; `SND_OVERFLOW` adds 256. With `SND_OVERFLOW2`
  the sound is not played and the position not read: `Con_DPrintf("%s: field_mask &
  SND_OVERFLOW2 (%d)\n", ...); return;`. An entity, `channel >> 3`, above `MAX_EDICTS` is
  `Host_Error`. `svc_sound_update_pos` reads the channel short and the position and moves the
  sound playing on that entity's channel, with the same check. `CL_ParseStaticSound` reads
  the sound as a byte under protocol 18 and a short otherwise.
- **H2-18.7** `CL_ClearState` sets `cl.current_frame = cl.current_sequence = 99;`,
  `cl.reference_frame = cl.last_frame = cl.last_sequence = 199;` and `cl.need_build = 2;`.
  `svc_reference` reads the frame and the sequence as bytes. With `need_build` 2 every frame's count
  is zeroed, `need_build` becomes 1 and the reference frame the current one. With a new sequence,
  when the reference frame is 1 to `MAX_FRAMES`, 5, frames 1 and 0 are merged. Each entity below
  `cl.num_entities` that is not next in the remove list joins frame 2 with its entry of frame 1, or
  else of frame 0. Frame 2's whole array then becomes frame 0. The merge compares each frame's next
  entry whether or not it is within the frame's count. Frames 1 and 2 are then emptied, `need_build`
  becomes 1 and the reference frame the current one. With the same sequence `need_build` becomes 0.
  Then every entity from 1 loses `BE_ON`, and each entity of frame 0 takes its entry's model and
  `BE_ON`. `svc_clear_edicts` reads a count byte and that many entity shorts, each losing `BE_ON`;
  while a frame is built the count and the entities are the remove list, which holds 150.
- **H2-18.8** `svc_updatename`, `svc_updatefrags`, `svc_updatecolors` and `svc_updateclass`
  refuse a slot at `maxclients` or above; a name is kept to `MAX_SCOREBOARDNAME`, 32, with its
  NUL, and the class is a byte. `svc_update_kingofhill` sets `sv_kingofhill = MSG_ReadShort() -
  1`. `svc_lightstyle` refuses a style at `MAX_LIGHTSTYLES`, 64, and keeps the string to
  `MAX_STYLESTRING`, 64, with its NUL. `svc_updatestat` refuses an index below 0 or at
  `MAX_CL_STATS`, 32.
- **H2-18.9** `svc_setangle_interpolate` reads three angles and moves each view angle an eighth of
  the way to it:
  - Both angles are standardised. One of 360 or more loses its whole turns. Any other, by "`else if
    (compangles[j][i] <= 360)`", gains one more turn than it has below 0. Then one above 180 loses a
    turn and one below -180 gains one.
  - The delta is capped to -180 to 180.
  - An eighth of the delta is added, and the sum is standardised the same way.

  `svc_set_view_flags` ors a byte into the view entity's draw flags and `svc_clear_view_flags`
  clears it; `svc_set_view_tint` sets its colour shade. `svc_plaque` reads a short and shows line
  `idx - 1` of `strings.txt` when `idx > 0 && idx <= host_string_count`, else nothing.
  `svc_midi_name` keeps the name to 128 bytes with its NUL and plays it. `svc_intermission` reads a
  byte. `CL_SetupIntermission` sets the intermission, the completed time and its screen from it:
  - 1 to 4 are the episode's ends, with message `n + 394` on `gfx/meso.lmp`, `egypt.lmp`,
    `roman.lmp` and `castle.lmp`.
  - 5 is the demo's, with 408 on `castle.lmp`.
  - 6 to 8 are the finale, with `n + 386` on `gfx/end-1.lmp` to `end-3.lmp`. 6 and 7 are printed
    delayed, white and at the top for 15 seconds, and are followed by 7 and 8. 8 is printed white,
    delayed and topmost.
  - 9 is the bundle's, with 391 white on `castle.lmp`.
  - 10 and 11 are the mission pack's, with 538 on `gfx/mpend.lmp` and 545 on `gfx/mpmid.lmp`.

  `if (oem.integer && num == 1)` the intermission is 9 instead. 12 is the menu's and starts without
  a server; any other number is `Host_Error("%s: Bad intermission number %d", ...)`.
- **H2-18.10** `svc_update_inv` reads a test byte; each of its bits 0 to 3 says a byte of
  `sc1` follows, from the low byte up, and bits 4 to 7 the same for `sc2`. Then each field
  whose bit is set, in `SC1_*` and `SC2_*` order, as H2-13 writes it; a puzzle piece is kept
  as `"%.9s"`. Then, `if (cl_protocol > PROTOCOL_RAVEN_111)`, `SC2_OBJ` and `SC2_OBJ2` each
  read a long into `cl.info_mask` and `cl.info_mask2` ("With protocol 18 ..., these bits get
  set somehow (?!): let's avoid them"). `CL_ParseEffect` reads the slot and the type as
  bytes, then what the type's shape holds as H2-7.3 writes it, the smoke's frame only `if
  (cl_protocol > PROTOCOL_RAVEN_111)`; a type no case names is `Host_Error ("%s: bad
  type")`. `CL_EndEffect` reads the slot byte and frees it. `CL_ClearState` frees them all.
- **H2-18.11** `svc_particle` is read as Quake's (PART-2.1): the origin, the direction as chars in
  sixteenths, the count byte, 255 standing for 1024, and the colour byte, which Hexen II's
  `R_RunParticleEffect` does not use (H2-19.2). The particle messages are read as follows:
  - `svc_particle2`: the origin as coordinates, the minimum and maximum velocity as floats, the
    colour as a short, then the count and the effect as bytes.
  - `svc_particle3`: the origin, the box as three bytes, the colour short, then the count and the
    effect bytes.
  - `svc_particle4`: the origin, the radius byte, the colour short, then the count and the effect
    bytes.

  `svc_raineffect` reads the origin and the size as coordinates, two angles kept in ints, the colour
  and the count as shorts; `svc_particle_explosion` the origin and the colour, radius and counter as
  shorts. Each runs its effect in Hexen II's particles (H2-19).
- **H2-18.12** Hexen II's `CL_ParseTEnt` reads the type byte. `TE_SPIKE`, `TE_SUPERSPIKE`,
  `TE_GUNSHOT`, `TE_EXPLOSION`, `TE_LAVASPLASH` and `TE_TELEPORT` read and sound as Quake's
  (CLIENT-6.1), the explosion's light too (its red colour only with `gl_colored_dynamic_lights`, 0
  by default), but run Hexen II's particles (H2-19): `R_RunParticleEffect` with counts 10, 20 and
  20, `R_ParticleExplosion`, `R_LavaSplash` and `R_TeleportSplash`. `TE_WIZSPIKE` and
  `TE_KNIGHTSPIKE` run `R_RunParticleEffect` with counts 30 and 20 and their sounds commented out;
  `TE_LIGHTNING1` to `TE_LIGHTNING3` read a short and six coordinates and do nothing. The streams,
  `TE_STREAM_LIGHTNING_SMALL` 24 to `TE_STREAM_FAMINE` 32, run `ParseStream`. It reads, in order:
  - the entity short;
  - the flags byte, whose low four bits are the tag;
  - the duration byte in twentieths of a second;
  - a skin byte, for `TE_STREAM_COLORBEAM` only;
  - the source and the destination.

  `NewStream` takes the stream with the same entity and tag, else the first with no model or ended
  before `cl.time`, else prints `"stream list overflow\n"`; an unused slot is all zero, so entity 0
  with tag 0 matches it. The stream ends at `cl.time + duration`, and with `STREAM_ATTACHED` keeps
  its source less the entity's origin as its offset; without it, the slot's offset stays as it was.
  Any other type is `Sys_Error ("%s: bad type")`.
- **H2-18.13** **Withdrawn** 2026-12-11: it said this host has no MIDI driver or MIDI streamer;
  replaced by H2-18.14 (`S_UpdateSoundPos`), H2-18.15 (`BGM_PlayMIDIorMusic`) and H2-18.16 (the
  host's synthesizer).
- **H2-18.14** `S_UpdateSoundPos (entnum, entchannel, origin)` (`engine/h2shared/snd_dma.c`)
  copies the origin into the first channel from `NUM_AMBIENTS` to `NUM_AMBIENTS +
  MAX_DYNAMIC_CHANNELS - 1` started on that entity and channel, and does nothing when none
  is; unlike `S_StopSound` (SND-2.6) it skips the ambient channels.
- **H2-18.15** `BGM_PlayMIDIorMusic (filename)` (`engine/h2shared/bgmusic.c`) stops the music
  and, for an empty name, prints `"null music file name\n"` to developers. A name with an
  extension is played by `BGM_Play` from the directory of the handler that takes the
  extension, `music/` for a streamer and `midi/` (`MIDI_DIRNAME "midi"`) for `.mid`, else
  `"Unhandled extension for %s\n"` is printed. A name without one walks the handlers in their
  order, the streamers (Ogg Vorbis first) then MIDI, trying `music/<name>.<ext>` and
  `midi/<name>.mid`, and keeps a file only from a higher search path than the one kept:
  "`if (path_id > prev_id)`", so on the same path the first handler's file wins. With
  `bgm_extmusic` 0 only MIDI is tried: "`if (! MIDITYPE(handler->type) && (no_extmusic ||
  !bgm_extmusic.value)) goto _next;`". With no file, `"Couldn't handle music file %s\n"` is
  printed, as it is when the file found does not open. The music loops, `bgmloop` being
  `true` from `BGM_Init`. This host's streamer is Ogg Vorbis (RRE-3.5) and its MIDI handler
  is H2-18.16's; a file in `music/` at the install's root (H2-26.6) ranks below every search
  path.
- **H2-18.16** uHexen2 sends a song to the system's MIDI device, or to a patch set the player
  installs, and plays nothing without one. This host plays it itself, so it needs no setup.
  `rustysynth` sequences and synthesizes a standard MIDI file at 44100 Hz in stereo, and the sound
  is fed to the music as a stream (SND-6). It uses the General MIDI SoundFont GeneralUser GS v2.0.3,
  which the host bundles. The song loops by itself: past its last event it plays again from its
  first, and the notes still sounding are let go to ring on rather than cut, as a MIDI device left
  playing would let them. A file is refused with an error and does not open, as H2-18.15's
  "`Couldn't handle music file`", in either case:
  - It breaks a standard MIDI file's shape: no `MThd` header of length 6, no track, a division that
    is not a positive number of ticks a quarter note, a track that is not `MTrk` or of negative
    length, a variable-length number of more than four bytes, a track whose ticks pass 2^31 - 1, or
    an event past the file's end.
  - The synthesizer refuses it.

  The SoundFont is read while a Hexen II map loads, on a thread of its own, so the first song does
  not stall a frame.
### Constants

| Name | Value | Source |
| --- | --- | --- |
| `MAX_MODELS` | 512 | `engine/hexen2/quakedef.h` |
| `MAX_SOUNDS_OLD` | 256 | `engine/hexen2/quakedef.h` |
| `MAX_SOUNDS_H2MP`, `MAX_SOUNDS` | 512 | `engine/hexen2/quakedef.h` |
| `MAX_STATIC_ENTITIES` | 256 | `engine/hexen2/client.h` |
| `MAX_STYLESTRING` | 64 | `engine/hexen2/quakedef.h` |
| `MAX_SCOREBOARDNAME` | 32 | `engine/hexen2/client.h` |
| `MAX_CLIENT_STATES` | 150 | `engine/hexen2/protocol.h` |
| `MAX_FRAMES` | 5 | `engine/hexen2/protocol.h` |
| `MAX_STREAMS` | 32 | `engine/hexen2/cl_tent.c` |
| `STREAM_ATTACHED` | 16 | `engine/hexen2/cl_tent.c` |
| `BE_ON` | 1 | `engine/hexen2/protocol.h` |
| `INTERMISSION_PRINT_TOP` | 8 | `engine/hexen2/client.h` |
| `INTERMISSION_PRINT_TOPMOST` | 16 | `engine/hexen2/client.h` |
| `INTERMISSION_PRINT_WHITE` | 32 | `engine/hexen2/client.h` |
| `INTERMISSION_PRINT_DELAY` | 64 | `engine/hexen2/client.h` |

## H2-19 Particles

**Source:** `engine/hexen2/r_part.c`, `R_InitParticles`, `R_DarkFieldParticles`,
`AllocParticle`, `R_ClearParticles`, `R_RunParticleEffect`, `R_RunParticleEffect2`,
`R_RunParticleEffect3`, `R_RunParticleEffect4`, `R_ParticleExplosion`,
`R_ColoredParticleExplosion`, `R_LavaSplash`, `R_TeleportSplash`, `R_RunQuakeEffect`,
`R_SunStaffTrail`, `RiderParticle`, `GravityWellParticle`, `R_RocketTrail`, `R_RainEffect`,
`R_SnowEffect`, `R_DrawParticles`, `R_UpdateParticles`; `engine/hexen2/particle.h`, `ptype_t`,
`rt_type_t`, `particle_t`; `engine/h2shared/mathlib.h`, `Q_sqrt`, `Q_rsqrt`,
`_inl_VectorNormalizeFast`, `q_sincosrad`; `engine/h2shared/gl_vidsdl.c`, `VID_InitPalette`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`). Hexen II keeps Quake's particle
pool and list (PART-1) with its own types, ramps, effects and movement. The GL build is the
reference: `q_sincosrad` is `sin` and `cos` of the float angle, and a snowflake's count is the
GL one. `R_ParticleExplosion2` and `R_BlobExplosion` are defined but nothing calls them, and
`R_ReadPointFile_f` is a console command; none is part of this section.

### Behaviour

- **H2-19.1** `R_InitParticles` makes `MAX_PARTICLES`, 7000, particles, or `-particles`'s count,
  at least `ABSOLUTE_MIN_PARTICLES`, 512. `AllocParticle` takes a free particle to the head of
  the active list, and an effect stops when none is free. A particle has a float colour, below
  256 the palette's and 256 to 511 the translucent table's, a ramp, a death time, a type byte,
  and a snowflake's box (`min_org`, `max_org`), size (`count`) and flags. A field an effect
  does not set keeps what the particle last held; this port gives such a field 0, which only
  a snow type sent by the server could read. `R_ClearParticles` frees them all; the trails'
  `tracercount` and the swirls' `rider_origin` are statics it does not touch.
- **H2-19.2** `R_RunParticleEffect (org, dir, color, count)` ignores `color`. For each of
  `count` particles, with `count` 1024 it is a rocket explosion's particle (H2-19.4) of index
  `i`; otherwise it dies at `cl.time + 0.1 * (rand() % 5)`, has colour `256 + 16 + 12 + (rand()
  & 3)` and type `pt_slowgrav`, and each axis is `org + ((rand() & 15) - 8)` moving at `dir *
  15`.
- **H2-19.3** `R_RunParticleEffect2`, `3` and `4` make `count` particles of the server's colour and
  type, dying at `cl.time + 2` with ramp 0. For each axis `num = rand() * (1.0 / RAND_MAX)` is drawn
  first, then the offset:
  - The second's offset is `org + ((rand() & 8) - 4)`, moving at `dmin + (dmax - dmin) * num`.
  - The third's offset is `org + ((rand() & 15) - 8)`, moving at `(box * num * 2) - box`.
  - The fourth's offset is the third's, moving at `(radius * num * 2) - radius`.

  A type byte past `pt_redfire` names no case of the update and moves as `pt_static`. `RAND_MAX` is
  the C library's, here glibc's `0x7fffffff`, the client's `rand ()` (CLIENT-5).
- **H2-19.4** `R_ParticleExplosion (org)` makes 1024 particles dying at `cl.time + 5`,
  coloured `ramp1[0]` with ramp `rand() & 3`, an odd index `pt_explode` and an even one
  `pt_explode2`, each axis `org + ((rand() & 31) - 16)` moving at `(rand() & 511) - 256`.
  `R_ColoredParticleExplosion (org, color, radius, counter)` makes `counter` of `color` dying
  at `cl.time + 3` with ramp `rand() & 3`, odd `pt_c_explode` and even `pt_c_explode2`, each
  axis `org + ((rand() % (radius * 2)) - radius)` at `(rand() & 511) - 256`; a radius of 0
  divides by 0, which ends uHexen2, and here is an error that stops the client.
- **H2-19.5** `R_LavaSplash (org)` and `R_TeleportSplash (org)` are Quake's (PART-2.5,
  PART-2.6) with the direction normalised by `VectorNormalizeFast` (H2-19.11) and the
  teleport's position `org[0] + i + (rand() & 3)` added left to right in floats.
  `R_DarkFieldParticles (ent)` is the teleport splash on `i` and `j` from -16 to 8 and `k`
  from 0 to 24 in steps of 8, from the entity's origin, coloured `150 + (rand() % 6)`.
- **H2-19.6** `R_RainEffect (org, e_size, x_dir, y_dir, color, count)` makes `count` drops: velocity
  `x_dir`, `y_dir` and `-(rand() % 956)`, less 256 more when above -256; death at `cl.time -
  (e_size[2] / vel[2])`; the colour; ramp `rand() & 3`; type `pt_rain`; and the position `org +
  (rand() % (int)e_size)` across and `org[2]` up. `R_SnowEffect (org1, org2, flags, alldir, count)`
  makes `count * snow_active` flakes (`snow_active` 1), each with:
  - velocity `alldir`, with the up `alldir[2] * ((rand() & 15) + 7) / 10`;
  - the flags;
  - a count of 69 when `(rand() & 0x7f) <= 1`, else `(rand() & 31) + 10` for `SFL_FLUFFY` or for
    `SFL_MIXED` when `rand() & 3`, else 10;
  - colour `26 + (rand() % 5)` with `SFL_HALF_BRIGHT`, else `18 + (rand() % 12)`, plus 256 without
    `SFL_NO_TRANS`;
  - death at `cl.time + 7`;
  - ramp `rand() & 3`;
  - type `pt_snow`;
  - a position of `org1 + (rand() % (int)(org2 - org1))` across at `org2[2]`;
  - the box `org1` to `org2`.

  The position is placed again up to 50 times while its world leaf is not empty. When it still is
  not, the client stops with `Sys_Error ("Snow entity top plane is not in an empty area (sorry!)")`.
  A box under one unit across divides by 0, which ends uHexen2, and here is an error that stops the
  client, as the snow's `Sys_Error` is.
- **H2-19.7** `R_RunQuakeEffect (org, distance)` makes 100 particles of type `pt_quake`, with:
  - death at `cl.time + 0.3 * (rand() % 5)`;
  - colour `(rand() & 3) + ((rand() % 3) * 16) + (13 * 16) + 256 + 11` (C does not order the two
    draws; this port takes them left to right, as GCC does);
  - ramp 0;
  - a position `distance * num` from `org` at the angle `num * 2 * M_PI` of a second `num`, on
    `org[2]`;
  - after a third draw that it drops, a velocity of `(num * 40) - 20` across and `65 * num + 80` up.

  `R_SunStaffTrail (source, dest)` steps `source`, the stream's own, one unit along its fast
  direction for each particle. It makes a `pt_spit` particle every 10 units of the fast length. Each
  dies at `cl.time + 2` with ramp `rand() & 3` on `ramp6`. It is at `source + ((rand() & 3) - 2)`,
  moving `(rand() % 10) - 5` across and `rand() % 10` up.

  `RiderParticle (count, origin)` and `GravityWellParticle (count, origin, color)` set
  `rider_origin` and make `count` particles dying at `cl.time + 4` with ramp 0. The first's are type
  `pt_rd` coloured `256 + 16 + 15`, and the second's `pt_gravwell` coloured `color + (rand() & 15)`.
  Each is placed by the angle `(rand() % 360) / (2 * M_PI)` and the radius `300 + (rand() & 255)`.
  Its position is `sin` and `cos` of the angle times the radius from `origin`, and `(rand() & 255) -
  30` up. It moves `(rand() & 255) - 127` on each axis.
- **H2-19.8** `R_RocketTrail (start, end, type)` steps from `start` along the fast direction
  (H2-19.11). The particles for each step and the step's length are:
  - `rt_spit`: a particle per unit and a unit a step.
  - `rt_ice`: 15 and 15.
  - `rt_acidball`: 5 and 1, with a life of 0.8.
  - Any other: 3 and 3.

  Each particle dies at `cl.time + life`, 2 by default, with velocity 0 until its type sets it. The
  types are:
  - The rocket trail is `pt_fire` with ramp `rand() & 3` on `ramp3`, at `start + ((rand() % 6) -
    3)`.
  - Smoke is the same, two steps up the ramp.
  - Blood and slight blood are `pt_slowgrav` coloured `134 + (rand() & 7)`, at the rocket trail's
    position. Slight blood steps twice.
  - The tracers last 0.5 seconds at `start`, static. The first is coloured `130 + (rand() & 6)` and
    the second `230 + ((tracercount & 4) << 1)`. `tracercount` counts both. They move 30 to the
    side, to the right of the direction when it is odd.
  - The bloodshot is `pt_darken` coloured `136 + (rand() & 5)`, at `start + ((rand() & 3) - 2)`,
    stepping twice.
  - The voor trail is static, `9*16 + 8 + (rand() & 3)`, for
    0.3 seconds at `start + ((rand() & 15) - 8)`.
  - The fireball, acid ball, ice and spit have their own type, at `start + ((rand() & 3) - 2)`
    lifted 2. Their ramp is `rand() & 3` on `ramp4`, `ramp10`, `ramp5` and `ramp6`. The fireball's
    speed is `(rand() % 200) - 100`. The acid ball's is `(rand() % 40) - 20`, and it lives 0.5. The
    ice's is `(rand() % 16) - 8`, with `(rand() % 20) - 40` up. The spit's is `(rand() % 10) - 5`,
    with `rand() % 10` up.
  - The spell is `pt_spell` on `ramp6`, at `start + ((rand() & 3) - 2)`. It draws a speed of three
    `rand() % 10` and replaces it with the direction times -10.
  - The vorpal missile is `pt_vorpal`, `44 + (rand() & 3) + 256`, at `start + ((rand() % 48) - 24)`
    across and `(rand() & 15) - 8` up.
  - The set staff is `pt_setstaff` coloured `ramp9[0]` with ramp `rand() & 3`, at `(rand() % 6) - 3`
    across and `(rand() % 10) - 5` up, moving `(rand() & 7) - 4` across.
  - The magic missile is coloured `148 + (rand() & 11)` with ramp `rand() & 3`, and the bone shard
    `368 + (rand() & 16)`. Each is at `(rand() % 48) - 24` on every axis, falling `(rand() & 15) +
    8`.
  - The scarab is `250 + (rand() & 3)` at `start + (rand() & 7)`, falling `rand() & 7`.
- **H2-19.9** `R_UpdateParticles` takes `frametime = cl.time - cl.oldtime`, the rates `time1` to
  `time4` 5, 10, 15 and 20 times it, `grav` and `grav2` 0.05 and 0.025 of `frametime * sv_gravity`
  in doubles, `dvel = 4 * frametime` and `percent = frametime / HX_FRAME_TIME` (0.05). It frees each
  particle with `die < cl.time`, then walks the rest from the newest. Rain moves four steps of a
  thousandth of its velocity and then its velocity times `frametime - .004`. A snowflake with no
  velocity goes when its colour is `256 + 31`, else counts its ramp up by 1 and at 7 turns one
  colour more translucent and counts again. A moving flake turns with `snow_flurry` 1 (the default)
  and `rand() & 31`. `((rand() * (2.0 / RAND_MAX)) - 1) * 30` is added to its x and y, and to its z
  when `rand() & 7` or it rises faster than 10. The result is normalised fast and multiplied by its
  `Q_sqrt` speed. Every moving flake then moves by its velocity times `frametime`. With
  `SFL_IN_BOUNDS` it dies outside its box. Otherwise, in a world leaf that is not empty, it dies
  with `SFL_NO_MELT`. Without that flag it takes 0.2 of the step as its velocity and backs out by it
  until its leaf is empty. It dies after the sixth try. When it gets out it stops with ramp 0. Any
  other particle moves by its velocity times `frametime`.
- **H2-19.10** Then each type: `pt_fire`, `pt_explode` and `pt_explode2` are Quake's (PART-3.1) on
  `ramp3`, `ramp1` and `ramp2`, the ramp compared as an int. `pt_c_explode` and `pt_c_explode2` run
  as `pt_explode` and `pt_explode2` but, instead of a ramp's colour, lose 1 and 2 of it while their
  rate is not 0. `pt_grav` and `pt_slowgrav` fall by `grav`, `pt_fastgrav` and `pt_quake` by four
  times it, `pt_quake` spreading 1.05 times across. `pt_fireball`, `pt_spit`, `pt_ice` and
  `pt_spell` run `ramp4`, `ramp6`, `ramp5` and `ramp7` to 16 at `time3`, `time3`, `time4` and
  `time2`, the ice falling. `pt_acidball` runs at `time4 * 1.4` through `ramp10` and from 15
  `ramp11` to 23, falling. `pt_test` rises 1.3 and runs `ramp8` at `time3`, dying at 13, or past 10
  while it rises slower than 20. `pt_rd` and `pt_gravwell`, while `frametime` is not 0, add
  `percent` to the ramp. They die past 50 and 35, with the ramp held there. They move `1 / (51 -
  ramp)` and `1 / (36 - ramp)` of the way to `rider_origin`. The rider's colour is `256 + 16 + 16 -
  (ramp / (50/16))`, the 3 an int division. `pt_vorpal` loses a colour a frame and dies at `37 +
  256` or below. `pt_setstaff` runs `ramp9` to 16 at `time1`, spreads `1.08 * percent` times across
  and falls by `grav2`. `pt_redfire` runs `ramp12 + 256` to 8 at `frametime * 3`, slows to 0.9
  across and rises by `grav / 2`. `pt_magicmissile` loses a colour, kept at least 149, and dies past
  ramp 16 at `time1`. `pt_boneshard` and `pt_scarab` lose a colour and die below 368 and 250.
  `pt_darken` falls, loses a colour and dies on reaching 16, 32 and on by 16 to 192, 200, 208 or
  224. `pt_static`, `pt_blob`, `pt_blob2`, `pt_rain` and `pt_snow` have no case.
- **H2-19.11** `VectorNormalizeFast (v)` scales `v` by `Q_rsqrt` of its dot product and
  returns `Q_sqrt` of it: `Q_sqrt` takes the float's bits less `1 << 23`, halved, plus `1 <<
  29`; `Q_rsqrt` the bits `0x5f3759df - (i >> 1)` and one Newton step, `y * (1.5F - (x * 0.5F *
  y * y))`. A zero vector stays zero and its length comes out negative, so a trail of no length
  makes no particle.
- **H2-19.12** GL's `R_DrawParticles` draws every active particle in the colour `((int)
  p->color) & 0x01ff`: below 256 the palette's `d_8to24table`, from 256 the translucent table
  `d_8to24TranslucentTable[color - 256]`. A snowflake is drawn at the scale `count / 10` (an
  int division) and, by its count, from the particle texture's fourth corner at 69 or more,
  its third at 40, its second at 30, else its first.
- **H2-19.13** The particle's triangle (`R_DrawParticles`) has three corners: the particle's origin,
  and the origin plus `1.5 * vup` and `1.5 * vright` times the scale. The base scale is 1, or a
  snowflake's `count / 10`. Nearer than 20 units along `vpn` the scale is the base. Beyond that it
  is the base plus 0.004 a unit. Its corners take `ptex_coord[i]`: `{1, 0}, {1, 0.5}, {0.5, 0}` for
  the first, `{0, 1}, {0.5, 1}, {0, 0.5}` for the second, `{0, 0}, {0.815, 0}, {0, 0.815}` for the
  third and `{1, 1}, {1, 0.18}, {0.18, 1}` for the fourth. `R_InitParticleTexture`
  (`engine/hexen2/gl_rmisc.c`) makes the texture 16 by 16, white, with `dottexture[x][y] * 255` as
  the alpha of `data[y][x]`: four drawings of a dot and flakes, one in each quarter.
- **H2-19.14** `VID_InitPalette` (`engine/h2shared/gl_vidsdl.c`) builds
  `d_8to24TranslucentTable` from the palette: entry `i * 16 + p`, for `i` and `p` 0 to 15, is
  the palette's colour `ColorIndex[i]` with the alpha `ColorPercent[15 - p]`, where
  `ColorIndex` is `0, 31, 47, 63, 79, 95, 111, 127, 143, 159, 175, 191, 199, 207, 223, 231` and
  `ColorPercent` is `25, 51, 76, 102, 114, 127, 140, 153, 165, 178, 191, 204, 216, 229, 237,
  247`. A palette colour is drawn with `glColor3ubv`, opaque.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `MAX_PARTICLES` | 7000 | `engine/hexen2/r_part.c` |
| `ABSOLUTE_MIN_PARTICLES` | 512 | `engine/hexen2/r_part.c` |
| `HX_FRAME_TIME` | 0.05 | `engine/hexen2/quakedef.h` |
| `ramp1` | 416 to 430 by 2 | `engine/hexen2/r_part.c` |
| `ramp2` | 388, 390, 392, 394, 396, 397, 398, 399 | `engine/hexen2/r_part.c` |
| `ramp3` | 0x6d, 0x6b, 6, 5, 4, 3, 0, 0 | `engine/hexen2/r_part.c` |
| `ramp4`, `ramp9` | 416 to 431 | `engine/hexen2/r_part.c` |
| `ramp5` | 400 to 415 | `engine/hexen2/r_part.c` |
| `ramp6` | 256 to 271 | `engine/hexen2/r_part.c` |
| `ramp7` | 384 to 399 | `engine/hexen2/r_part.c` |
| `ramp8` | 175 down to 166, then 13 to 18 | `engine/hexen2/r_part.c` |
| `ramp10` | 432 to 447 | `engine/hexen2/r_part.c` |
| `ramp11` | 424 to 431 | `engine/hexen2/r_part.c` |
| `ramp12` | 136 to 143 | `engine/hexen2/r_part.c` |
| `SFL_FLUFFY`, `SFL_MIXED`, `SFL_HALF_BRIGHT`, `SFL_NO_MELT`, `SFL_IN_BOUNDS`, `SFL_NO_TRANS` | 1, 2, 4, 8, 16, 32 | `engine/hexen2/r_part.c` |

## H2-20 The relink

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`, `engine/hexen2/cl_main.c`
(`CL_RelinkEntities`), `engine/hexen2/gl_rmain.c` (`R_RotateForEntity2`, the cvars),
`engine/hexen2/gl_rsurf.c` (`R_AddDynamicLights`) and `engine/h2shared/gl_model.h` (the
flags). Hexen II's relink is Quake's (CLIENT-5) but for what
follows.

- **H2-20.1** "`if (ent->msgtime != cl.mtime[0] && !(ent->baseline.flags & BE_ON))`": an entity
  the latest message left out loses its model only when the frames do not have it (H2-18.7).
  One that stays, and one with `forcelink`, is moved to its last message's origin and angles,
  "`if (ent->forcelink || ent->msgtime != cl.mtime[0])`".
- **H2-20.2** **Withdrawn** 2026-12-11: it said the GL build's lighting never reads the dark
  light's `dl->dark`, where uHexen2's `R_AddDynamicLights` takes it away; replaced by H2-20.6.
- **H2-20.3** The trail is the first of the model's flags in this order:
  - `EF_GIB`: blood.
  - `EF_ZOMGIB`: slight blood.
  - `EF_BLOODSHOT`, `EF_TRACER` and `EF_TRACER2`: their own.
  - `EF_ROCKET`: the rocket trail.
  - `EF_FIREBALL` and `EF_ACIDBALL`: their own, each with a light of `120 - (rand() % 20)` until
    `cl.time + 0.01`.
  - `EF_ICE`: its own.
  - `EF_SPIT`: its own, with a light of `-120 - (rand() % 20)` until `cl.time + 0.05`.
  - `EF_SPELL`: its own.
  - `EF_GRENADE`: smoke.
  - `EF_TRACER3`: the voor trail.
  - `EF_VORP_MISSILE` and `EF_SET_STAFF`: their own.
  - `EF_MAGICMISSILE`: its own, only when "`(rand() & 3) < 1`".
  - `EF_BONESHARD` and `EF_SCARAB`: their own.

  Under `gl_extra_dynamic_lights` the vorpal, magic missile and scarab missiles light, of `240 -
  (rand() % 20)` until `cl.time + 0.01`. The trail is drawn before its light.
- **H2-20.4** Under `gl_colored_dynamic_lights` the lights take colours (red, green, blue):
  - the muzzle flash 1, 1, 0.5;
  - the bright light 0.8, 0.8, 1;
  - the dim light 0.8, 0.6, 0.2;
  - `EF_LIGHT` 0.8, 0.4, 0.2;
  - the fireball 0.8, 0.2, 0.2;
  - the acid ball 0.2, 0.8, 0.2;
  - the spit 0.2, 0.6, 0.2;
  - the vorpal 0.3, 0.3, 0.8;
  - the magic missile 0.1, 0.1, 0.8;
  - the scarab 0.9, 0.6, 0.1.

  The dark light keeps `CL_AllocDlight`'s white. Both cvars are `CVAR_ARCHIVE` with the default 0,
  and each is read as its `integer`.
- **H2-20.5** A model with `EF_ROTATE` (8) is drawn at the yaw
  "`anglemod((e->origin[0] + e->origin[1])*0.8 + (108*cl.time))`" (`R_RotateForEntity2`), which
  the client sets as the entity's yaw. An entity with `EF_NODRAW` (0x80) is relinked, its
  effects and trail included, but not drawn.
- **H2-20.6** The effects: `EF_BRIGHTFIELD` is commented out, and bit 1 is not Hexen II's;
  `EF_DARKFIELD` (0x20) runs `R_DarkFieldParticles`. An entity's effects light it:
  - `EF_MUZZLEFLASH` (2) lights 16 up and 18 along the entity's forward, with a radius of `200 +
    (rand() & 31)` and `minlight` 32, until `cl.time + 0.1`.
  - `EF_BRIGHTLIGHT` (4) lights 16 up, with a radius of `400 + (rand() & 31)`.
  - `EF_DIMLIGHT` (8) and `EF_DARKLIGHT` (0x10) light at the origin, with a radius of `200 + (rand()
    & 31)`.
  - `EF_LIGHT` (0x40) has a radius of 200.

  The last four last until `cl.time + 0.001`. Each is `CL_AllocDlight (i)`, so a later one replaces
  an earlier. The dark light sets `dl->dark`, and `R_AddDynamicLights` takes its share away from
  each channel, "`bl[0] -= (int)(((brightness * cred) < bl[0]) ? (brightness * cred) : bl[0]);`",
  down to none, where the others add theirs.

## H2-21 The client's effects

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`, `engine/hexen2/cl_effect.c`
(`CL_ParseEffect`, `CL_FreeEffect`, `CL_EndEffect`, `CL_LinkEntity`, `CL_UpdateEffects`,
`NewEffectEntity`, `FreeEffectEntity`) and `engine/hexen2/effects.h` (`EffectT`). H2-18.10 reads
an effect; this section is what the client makes of it.

- **H2-21.1** The effects' and the streams' models are loaded by name with
  "`Mod_ForName("models/...", true)`", which fails the game with `Host_Error` when one is
  missing. The client loads the 102 names `cl_effect.c` and `cl_tent.c` give after the server's
  precache, each not already in the list, those the game has; an effect that needs one the game
  lacks is an error.
- **H2-21.2** The effects draw from one pool of `MAX_EFFECT_ENTITIES` (256) entities.
  `NewEffectEntity` gives none "`if (cl_numvisedicts == MAX_VISEDICTS)`" or when every one is
  in use; otherwise the first free one, cleared. An effect that cannot have each entity it needs
  sets `ImmediateFree`: the entities it took are given back and its type set to `CE_NONE`.
- **H2-21.3** `CL_ParseEffect` makes each type's entities at the effect's origin. A smoke, an
  explosion, a spark, a flash, the teleporter's body and a bone shard take one entity each. Its
  sprite or model goes by type. The smokes are `DRF_TRANSLUCENT` (128), but these keep their own:
  - the red cloud, the acid muzzle flash and the first flame wall;
  - the muzzle flash, `DRF_TRANSLUCENT | MLS_ABSLIGHT` at 51;
  - the flame stream, the same at 255 with the message's frame;
  - the ghost, the same at 127;
  - `CE_ONFIRE`, one of three flame walls by "`float rdm = rand() & 3;`" (below 1, below 2, else),
    translucent at 255 with the message's frame.

  `CE_YELLOWRED_FLASH` is translucent, `CE_ACID_EXPL` `MLS_ABSLIGHT` at 255 and `CE_LSHOCK`
  `MLS_TORCH` (3), its roll 90 and its scale 255. The four forward and back flashes are translucent.
  The teleporter's body is `SCALE_TYPE_XYONLY | DRF_TRANSLUCENT` at scale 100 with the message's
  skin. `CE_TELEPORTERPUFFS` takes eight translucent `telesmk2.spr`, the `i`-th at velocity `10*cos,
  10*sin, 0` of `45 * i` degrees ("`q_sincosdeg`", the GL build's `sin` of the float `ang*M_PI*2 /
  360`). `CE_CHUNK` takes `numChunks`, at most 16, after "`aveScale = 30 + 100 * (numChunks /
  40.0)`" of the count read. Each chunk draws, in order:
  - its speed, "`.80 + ((rand() % 4) / 10.0)`" times the source velocity in double, then "`(rand()
    % 140) - 70`" on each axis;
  - its angles, `rand() % 360` each;
  - its scale, `aveScale + (rand() % 40)` as an `int`;
  - "`final = (rand() % 100) * .01`", a float the type's model table compares against double bounds.

  Ice also draws its frame, `rand() % 2`, and is `DRF_TRANSLUCENT | MLS_ABSLIGHT` at 127. Clear
  glass and webs are translucent; clear glass skin 1, red glass 2, webs 3, brown stone and bone 1.
  Last, three spins of "`(rand() % 850) - 425`" on each axis, chunk `i` taking spin `i % 3`.
- **H2-21.4** `CL_UpdateEffects` runs after `R_UpdateParticles`, each effect in slot order, "`if
  (!frametime) return;`" for `frametime = cl.time - cl.oldtime`. The rain adds the frame's time to
  `next_time` and at `wait` runs `R_RainEffect` from the low corner at the top, its direction's
  first two `(int)`, and zeroes it. The snow does so at 0.10 when `VectorNormalizeFast` of the
  effect's middle at the view's height less `r_origin` (the last frame drawn's view origin) is below
  1024. The fountain runs `R_RunParticleEffect2` with `pt_fastgrav` from its position over the box
  `-3, -3, 2` to `3, 3, 10` along `vright`, `vforward` and `vup`, each times the move direction's
  axis, times 15. The quake runs `R_RunQuakeEffect`. The rider's death adds the frame's time and at
  1 takes a stage and 1 off. Its particles turn on the circle of 30 at `q_sincosrad (time_amount *
  2 * M_PI)`, with `stage + 1` through stage 6 and 0 after. At stage 7 `cl.cshifts[CSHIFT_BONUS]`
  becomes white at 256. Past 13 the effect is freed. The gravity well adds twice the frame's time,
  less 1 once at 1, is freed once its lifetime is below `cl.time`, and otherwise runs
  `GravityWellParticle (rand() % 8, ...)` on the same circle.
- **H2-21.5** A smoke adds the frame's time and moves by `frametime / framelength` of its velocity,
  `framelength` 0 read as `HX_FRAME_TIME` (0.05), and steps a frame each `framelength`. An explosion
  or spark steps a frame each `HX_FRAME_TIME`, `CE_BG_CIRCLE_EXP` each twice that, its float time
  compared to and lessened by the double. Each is freed at its model's `numframes`. The vorpal shock
  swaps skins 0 and 1 and loses 10 of its scale a frame, freed at 10. A flash runs forward and at
  `numframes - 1` turns back a frame, freed at frame 0 or below once back. The puffs step the
  first's frame at `HX_FRAME_TIME`, are freed at its `numframes`, and otherwise each moves by
  `frametime / .05` of its velocity on that frame. The teleporter's body loses 15 of its scale each
  `HX_FRAME_TIME`, turns 45 degrees of yaw a frame and is freed at 10. A bone shard turns by its
  angular velocity and moves by its velocity, each times the frame's time, never freed here. A chunk
  effect takes the frame's time from 4 and is freed below 0. Each chunk moves by its velocity. Where
  the leaf it reaches is not `CONTENTS_EMPTY` it goes back and stops. Elsewhere it spins. Under
  `frametime * 3` left, its scale is "`ent->scale *= .7`". Gravity takes `frametime * 500` from its
  velocity. Flesh leaves the blood shot trail, ice the ice trail and acid and green flesh the acid
  ball's, each only while moving; the meteor leaves smoke whether it moves or not. Each entity not
  freed joins the visible list while it has room, `CL_LinkEntity`.
- **H2-21.6** "`if (cl.Effects[idx].type) CL_FreeEffect(idx);`": an effect started in a slot in
  use frees the one there first. `CL_FreeEffect`, which `svc_end_effect` runs, gives back the
  effect's entities and clears the slot.
- **H2-21.7** `CL_UpdateTEnts` (`engine/hexen2/cl_tent.c`), after the relink, draws each stream with
  a model from `MAX_STREAM_ENTITIES` (128) entities a frame, which `NewStreamEntity` gives while
  "`cl_numvisedicts == MAX_VISEDICTS`" does not hold; when none is left the whole update ends. A
  stream past its end is skipped, but a lightning, large or small, until "`stream->endTime + 0.25 <
  cl.time`". An attached stream still alive takes its entity's origin plus its offset as its source.
  Its yaw and pitch are Quake's beam's (CLIENT-6.4) but for the forward length, `Q_sqrt`; from the
  source, an entity every 30 units of `VectorNormalizeFast`'s length, stepping its unit vector, the
  ice chunks first moved "`(int)(cl.time*40)%30`" units along. Each is lit `MLS_ABSLIGHT` at 128:
  - The chain is drawn as it is.
  - The first sunstaff is rolled "`(int)(cl.time*10)%360`". A second entity of its second model is
    rolled "`(int)(cl.time*50)%360`" and translucent.
  - The second sunstaff is rolled the same, at frame "`(int)(cl.time*10)%8`".
  - A lightning past its end is translucent at "`128 + (stream->endTime - cl.time)*192`". Before its
    end it is rolled `rand() % 360`, at frame `rand() % 6`.
  - Famine is rolled `rand() % 360`.
  - The colour beam is drawn in its skin.
  - The gaze is at frame "`(int)(cl.time*40)%36`".
  - The ice chunks are rolled `rand() % 360`, at frame `rand() % 5`.

  Then a sunstaff runs `R_SunStaffTrail` from its source to its destination once
  "`stream->lastTrailTime+0.2 < cl.time`", setting it to `cl.time`, and draws its two ends at the
  destination, the third model at scale "`80 + (rand() & 15)`" and the fourth translucent at "`150 +
  (rand() & 15)`".

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `MAX_EFFECT_ENTITIES` | 256 | `cl_effect.c` |
| `MAX_STREAM_ENTITIES` | 128 | `cl_tent.c` |
| `HX_FRAME_TIME` | 0.05 | `engine/hexen2/quakedef.h` |
| `DRF_TRANSLUCENT`, `MLS_ABSLIGHT`, `MLS_TORCH`, `SCALE_TYPE_XYONLY` | 128, 7, 3, 8 | `engine/hexen2/quakedef.h` |

## H2-22 The entity looks

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`, `engine/hexen2/gl_rmain.c`
(`R_DrawAliasModel`, `GL_DrawAliasFrame`, `R_DrawViewModel`, `R_DrawSpriteModel`,
`R_DrawEntitiesOnList`, `R_DrawTransEntitiesOnList`, `transCompare`) and
`engine/h2shared/gl_vidsdl.c` (`VID_InitPalette`). H2-17 carries an entity's `scale`,
`drawflags`, `abslight` and `colorshade`, and H2-15 the view model's draw flags and tint; this
section is how the GL build draws them. The GLQuake look is uHexen2's luminance build, the
QuakeSpasm look and uHexen2's own (H2-28) its RGBA build.

- **H2-22.1** `R_DrawAliasModel` gives a model its light by the first of these that holds:
  - An `EF_ROTATE` model has "`60 + 34 + sin(e->origin[0] + e->origin[1] + (cl.time*3.8)) * 34`"
    (the origins added as floats, the rest in double).
  - `MLS_ABSLIGHT` (7 of `MLS_MASKIN`) has "`e->abslight`".
  - Another model light style than `MLS_NONE` (0) has "`d_lightstylevalue[24+mls]/2`", an `int`
    half.
  - Any other has the light at the entity with the dynamic lights, capped at 128 and 192 as Quake's
    (REND-4.7).

  A given light is neither capped nor floored, and is over 200 as the found one is: "`shadelight =
  shadelight / 200.0`", and in the RGBA build "`VectorScale(lightcolor, 1.0f / 200.0f,
  lightcolor)`". No entity is a player for Quake's light floor.
- **H2-22.2** `GL_DrawAliasFrame` tints a model of non-zero `colorshade` by
  "`r = RTint[ColorShade]`" (and `GTint`, `BTint`), else `1`, in the luminance build only:
  "`glColor4f_fp (r*l, g*l, b*l, model_constant_alpha)`"; the RGBA build's
  "`l * lightcolor[0]`" takes none. `VID_InitPalette` fills the tints with
  "`RTint[i*16 + p] = ((float)r) / ((float)ColorPercent[15-p])`", `r` the palette's red at
  `ColorIndex[i]`: the colour and alpha of `d_8to24TranslucentTable` (H2-19.14), one over the
  other.
- **H2-22.3** A `scale` other than 0 and 100 stretches the model in its own space:
  "`entScale = (float)e->scale / 100.0f`"; `SCALE_TYPE_UNIFORM` (0 of `SCALE_TYPE_MASKIN`, 24)
  times each axis's scale by it with "`xyfact = zfact = (entScale-1.0)*127.95`",
  `SCALE_TYPE_XYONLY` (8) x and y with "`zfact = 1.0`", `SCALE_TYPE_ZONLY` (16) z with
  "`xyfact = 1.0`". The origin then moves by `SCALE_ORIGIN_MASKIN` (96):
  `SCALE_ORIGIN_CENTER` (0) "`scale_origin[0]-scale[0]*xyfact`" on x and y and
  "`scale_origin[2]-scale[2]*zfact`" on z, `SCALE_ORIGIN_BOTTOM` (32) the same with z's origin
  kept, `SCALE_ORIGIN_TOP` (64) with "`scale[2]*zfact*2.0`". A type or origin of none of these
  leaves `tmatrix` as the static array last held; we keep the model as it is. An `EF_ROTATE`
  model floats "`tmatrix[2][3] += sin(e->origin[0] + e->origin[1] + (cl.time*3)) * 5.5`".
- **H2-22.4** `DRF_TRANSLUCENT` (128) draws an alias model at "`model_constant_alpha =
  r_wateralpha.value`", blended; `r_wateralpha` is `{"r_wateralpha", "0.33", CVAR_ARCHIVE}`.
  `R_DrawEntitiesOnList` puts every sprite ("`case mod_sprite: item_trans = true;`") on the
  translucent list, which `R_DrawTransEntitiesOnList` draws after the water, sorted by
  "`return (a2->len - a1->len); // Sorted in reverse order`" over the squared distance from the
  eye, the farthest first, sprites with "`glDepthMask_fp(0)`". `R_SetupGL` has turned the
  alpha test off for the scene ("`glDisable_fp(GL_ALPHA_TEST)`"; `R_PolyBlend` turns it back
  on for the 2D layer), so a sprite is blended by its texels' alpha, uncut: with
  "`glColor3f_fp (1,1,1)`", or for a `DRF_TRANSLUCENT` one "`glColor4f_fp (1.0f, 1.0f, 1.0f,
  r_wateralpha.value)`" under `GL_MODULATE`. `transCompare` returns the `float` difference as an
  `int`, so two sprites less than one squared unit apart are equal to `qsort`, whose order is
  then unspecified; we keep their entity order. The alias and brush models on the same list are
  drawn in our alpha pass with the other entities that have an alpha (REND-14.1), not sorted
  among the sprites.
- **H2-22.5** `R_DrawViewModel` lights the view model at the light at it, "`if (ambientlight < 24)
  ambientlight = shadelight = 24;`", plus each dynamic light's "`add`" uncapped. It then draws it
  with `R_DrawAliasModel`. That function's `MLS_*` and `EF_ROTATE` light (H2-22.1) and colour shade
  (H2-22.2) still apply, from the view's `drawflags` and `colorshade` (`svc_set_view_flags`,
  `svc_clear_view_flags`, `svc_set_view_tint`).
- **H2-22.6** **Withdrawn** 2026-12-11: it said the world's water is blended at
  `r_wateralpha` as Quake's is, where uHexen2 blends only the liquids `Mod_SetDrawingFlags`
  marks `SURF_TRANSLUCENT`; replaced by H2-22.14.
- **H2-22.7** `Mod_LoadAllSkins` uploads a model's skins, after `Mod_FloodFillSkin`, with "`if
  (mdl_flags & EF_TRANSPARENT) tex_mode |= TEX_TRANSPARENT; else if (mdl_flags & EF_HOLEY) tex_mode
  |= TEX_HOLEY; else if (mdl_flags & EF_SPECIAL_TRANS) tex_mode |= TEX_SPECIAL_TRANS;`" (`1 << 12`,
  `1 << 14`, `1 << 15`); a skin of none of them is opaque. `GL_Upload8` takes each texel's palette
  colour. Index 255, whose `d_8to24table` alpha is 0 ("`255 is transparent`"), takes the colour of a
  neighbour instead. It is the first texel that is not 255 of those above ("`i > glt->width`"),
  below ("`i < s-glt->width`"), left ("`i > 0`") and right ("`i < s-1`"). With none, it takes the
  colour of index 0. Then `TEX_TRANSPARENT` gives index 0 alpha 0, an odd index "`(int)(255 *
  r_wateralpha.value) & 0xff`" as it is at the load, an even one 255; `TEX_HOLEY` gives index 0
  alpha 0, 255 keeping its 0; `TEX_SPECIAL_TRANS` makes each texel
  "`d_8to24table[ColorIndex[p>>4]]`" with the alpha "`ColorPercent[p&15]`". `R_DrawEntitiesOnList`
  puts a model of any of the three on the translucent list ("`(e->model->flags &
  (EF_TRANSPARENT|EF_HOLEY|EF_SPECIAL_TRANS))`"), drawn after the water with "`glDepthMask_fp(1)`"
  and blended by the skin's alpha under `GL_MODULATE` times `model_constant_alpha`:
  `EF_SPECIAL_TRANS` "`glBlendFunc_fp (GL_ONE_MINUS_SRC_ALPHA, GL_SRC_ALPHA)`",
  `model_constant_alpha = 1.0f` and "`glDisable_fp (GL_CULL_FACE)`" before `DRF_TRANSLUCENT` is
  looked at; the other two `r_wateralpha` for `DRF_TRANSLUCENT`, else 1. A `DRF_TRANSLUCENT` model
  of an opaque skin is blended the same way, writing depth. The alias models on the list are drawn
  in our alpha pass, not sorted among the sprites (H2-22.4).
- **H2-22.8** `R_RotateForEntity2` turns an alias model, its view model too, by "`glRotatef_fp
  (e->angles[1], 0, 0, 1)`", "`glRotatef_fp (-e->angles[0], 0, 1, 0)`" and "`glRotatef_fp
  (-e->angles[2], 1, 0, 0)`": Quake's turn (REND-4.5) with the roll the other way (a brush model's
  turn is Quake's: `R_DrawBrushModel` negates `angles[0]` and `angles[2]` before
  `R_RotateForEntity`'s "`glRotatef_fp (-e->angles[2], 1, 0, 0)`"). A model with `EF_FACE_VIEW` (`1
  << 16`) faces the eye. The direction from the entity to `r_origin`, normalized, gives its angles:
  - If "`angles[1] == 0 && angles[0] == 0`", "`yaw = 0`" and "`pitch = 90`" when "`angles[2] > 0`",
    else 270.
  - Otherwise "`yaw = (int) (atan2(angles[1], angles[0]) * 180 / M_PI)`". With "`forward = sqrt
    (angles[0]*angles[0] + angles[1]*angles[1])`", "`pitch = (int) (atan2(angles[2], forward) * 180
    / M_PI)`". Each is "`+= 360`" when below 0.

  The model is turned "`glRotatef_fp (-angles[0], 0, 1, 0)`", then "`glRotatef_fp (angles[1], 0, 0,
  1)`", then "`glRotatef_fp (-e->angles[2], 1, 0, 0)`". So a vertex is rolled, then yawed, then
  pitched. Its shading still reads the entity's own yaw.
- **H2-22.9** A player wears its class's colours (`engine/hexen2/gl_rmisc.c`,
  `R_TranslatePlayerSkin`; `gl_rmain.c`, `R_DrawAliasModel`). `R_Init` reads "`playerTranslation =
  (byte *)FS_LoadHunkFile ("gfx/player.lmp", NULL)`". The table starts as every index itself; "`top
  = (cl.scores[playernum].colors & 0xf0) >> 4`" and "`bottom = (cl.scores[playernum].colors & 15)`",
  each "`if (top > 10) top = 0;`", then "`top -= 1`"; "`colorA = playerTranslation + 256 +
  color_offsets[playerclass-1]`", "`colorB = colorA + 256`", "`sourceA = colorB + 256 + (top *
  256)`" and `sourceB` the same with `bottom`; for each index "`if (top >= 0 && (*colorA != 255))
  translate[i] = *sourceA;`" then "`if (bottom >= 0 && (*colorB != 255)) translate[i] = *sourceB;`".
  The texels are "`player_8bit_texels [playerclass-1]`" "`if (playerclass >= 1 && playerclass <=
  s)`", else the first class's, for `s` "`(gameflags & GAME_PORTALS) ? MAX_PLAYER_CLASS :
  MAX_PLAYER_CLASS - PORTALS_EXTRA_CLASSES`"; a class model's texels are its last single skin after
  `Mod_FloodFillSkin` (`h2shared/gl_model.c`, `Mod_LoadAllSkins`, by the model's name). They are
  scaled as GLQuakeWorld's (QW-25.6) with "`inwidth = paliashdr->skinwidth`" and "`inheight =
  paliashdr->skinheight`" of the entity's model, to 512 by 256 each "`>>= gl_playermip.integer`",
  `gl_playermip` registered "`{"gl_playermip", "0", CVAR_NONE}`", and uploaded opaque as one level.
  `R_DrawAliasModel` binds it "`if (e->colormap != vid.colormap && !gl_nocolors.integer)`" for an
  entity whose model is one of `player_models` (paladin, crusader, necro, assassin, succubus) and
  whose number less 1 is a client slot. A slot of class 0 is not translated (`CL_NewTranslation`'s
  "`if (!cl.scores[slot].playerclass) return;`"). The player wears the model's own skin where C
  reads past an array: a class of 0 or above 5 in `color_offsets`, or a row past the end of a short
  `gfx/player.lmp`. It does the same with no `gfx/player.lmp`, which C stops on (`Sys_Error`). The
  texture is made again when the colours, the class or `gl_playermip` change; C reads `gl_playermip`
  only when the colours or the model change. A class model the map did not precache has no texels
  here (0 for each); C keeps the last loaded.
- **H2-22.10** An alias entity's skin from 100 is a picture (`gl_rmain.c`, `R_DrawAliasModel`):
  "`if (skinnum >= 100)`", "`if (skinnum > 255) Sys_Error ("skinnum > 255");`", then the
  texture of "`q_snprintf (temp, sizeof(temp), "gfx/skin%d.lmp", skinnum)`" read by
  `Draw_CachePic` and uploaded by `GL_LoadPicTexture`'s "`GL_LoadTexture ("", pic->data,
  pic->width, pic->height, TEX_ALPHA|TEX_NEAREST)`": in `GL_Upload8` (`h2shared/gl_draw.c`)
  index 255 takes a neighbour's colour as in H2-22.7 and is clear, every other texel opaque. It
  replaces the model's skin; a player's class skin (H2-22.9) is bound after it. The pictures
  from 100 to 255 there are are read with the models; a number with no picture, or a picture
  of no texels, keeps the model's skin where C stops (`Draw_PicCheckError`), and so does a
  number over 255. The picture is drawn as a model skin is, mipmapped and filtered, not
  `TEX_NEAREST`.
- **H2-22.11** uHexen2 draws a flare over some models (`gl_rmain.c`, `R_DrawGlow`, `R_DrawAllGlows`;
  `h2shared/gl_model.c`, `Mod_SetAliasModelExtraFlags`). An alias model's glow is set by its name.
  The first of the chain's "`!q_strncasecmp (mod->name, "models/rflmtrch",15)`" tests to match
  decides. `q_strncasecmp` stops where either string ends, so "`"models/castrch",15`" matches only a
  name that ends there. "`models/shard`" also needs "`&& strlen(mod->name) == 12`". Each glow has
  its `glow_color`:
  - The torches and flames have `XF_TORCH_GLOW` in "`0.8f`", "`0.4f`", "`0.1f`". `models/eflmtrch`
    has `XF_TORCH_GLOW_EGYPT` too.
  - The mana has `XF_GLOW`.
  - The missiles have `XF_MISSILE_GLOW`.

  After `R_DrawEntitiesOnList` and before the particles, with "`glDepthMask_fp (0)`", "`glDisable_fp
  (GL_TEXTURE_2D)`", "`glShadeModel_fp (GL_SMOOTH)`" and "`glBlendFunc_fp (GL_ONE, GL_ONE)`", each
  alias entity on the list is drawn "`if ((gl_glows.integer && (clmodel->ex_flags & XF_TORCH_GLOW))
  || (gl_missile_glows.integer && (clmodel->ex_flags & XF_MISSILE_GLOW)) || (gl_other_glows.integer
  && (clmodel->ex_flags & XF_GLOW)) )`", the settings registered "`{"gl_glows", "0",
  CVAR_ARCHIVE}`", "`{"gl_other_glows", "0", CVAR_ARCHIVE}`" and "`{"gl_missile_glows", "1",
  CVAR_ARCHIVE}`". "`radius = 20.0f`", "`radius += 5.0f`" for `models/i_btmana`; `vp2` is the
  entity's origin less `r_origin`, "`distance = VectorLengthFast(vp2)`" (`Q_sqrt`'s estimate,
  H2-19.11), and only "`if (distance > radius)`" is it drawn, `vp2` then `VectorNormalizeFast`. A
  torch's is moved "`glTranslatef_fp (0.0f, 0.0f, 8.0f)`", an Egyptian torch's "`glTranslatef_fp
  (cos(e->angles[1]/180*M_PI)*8.0f, sin(e->angles[1]/180*M_PI)*8.0f, 16.0f)`", and an `EF_ROTATE`
  model's "`glTranslatef_fp (0, 0, sin(e->origin[0] + e->origin[1] + (cl.time*3))*5.5)`".
  "`intensity = (1024.0f - distance) / 1024.0f`", "`intensity = (1.0f - intensity)`", clamped to 0
  and 1, then "`intensity *= ((float)j / 255.0f)`" for `j` "`cl_lightstyle[STYLE].map[i % length] -
  'a'`" times 22 at "`i = (int)(cl.time*10)`", or 256 for a style of no letters: style 1 for a
  torch, 6 for a missile, 11 for the mana. The fan's centre, "`lightorigin[i] - vp2[i]*radius`", is
  in `glow_color` times the intensity (its alpha, which `GL_ONE, GL_ONE` does not read, is not
  kept); its rim, black, is "`for (i = 16; i >= 0; i--)`" with "`a = i / 16.0f * M_PI * 2`" the
  points "`lightorigin[j] + vright[j]*cos(a)*radius + vup[j]*sin(a)*radius`". Wound clockwise as the
  eye sees it, the fan survives `R_SetupGL`'s "`glCullFace_fp(GL_FRONT)`"; it is drawn unculled
  here.
- **H2-22.12** The lightmaps and the light at a point are scaled by the styles as
  `h2shared/r_light.c`'s `R_AnimateLight` animates them, the rule `lightstylevalue` reads (H2-4.18):
  - A style starting `1`, `2` or `3` steps through the letters after it at "`locusHz[1] =
    (int)(cl.time*20)`" and the like. One with no letters after the rate is 256.
  - Any other steps at 10 a second, its first byte a letter.

  uHexen2 has no blend between letters, so a Hexen II map's styles are never blended, whatever the
  look's `r_lerplightstyles` (REND-5.8) says; Quake's rule would read the rate's digit as a letter,
  `('2'-'a')*22`, below 0.

- **H2-22.13** Hexen II draws no colour at full brightness. Its `gfx/colormap.lmp` keeps only
  indexes 0 and 255 the same at every one of its 64 light levels. Quake's keeps 0 and 224 to 255,
  the colours its software renderer draws unlit. uHexen2's GL renderer, the look's authority, loads
  textures and skins with no fullbright layer: `fullbright` appears in its GL renderer only as
  `vid.fullbright`, set from the colormap and read nowhere in drawing, and the `r_fullbright`
  setting, which draws every surface unlit. So a texel or skin texel of 224 or above is lit as any
  other, where QuakeSpasm's look splits it into a glow (REND-13.24).
- **H2-22.14** `R_RenderBrushPoly` draws a brush entity's faces with
  "`glColor4f_fp(intensity, intensity, intensity, alpha_val)`": `intensity` is
  "`(float)e->abslight / 255.0f`" when "`(e->drawflags & MLS_ABSLIGHT) == MLS_ABSLIGHT`", else
  1, and `alpha_val` is "`r_wateralpha.value`" for `DRF_TRANSLUCENT`, else 1. Either flag
  draws the faces under `GL_MODULATE` with no lightmap (`DrawGLPoly` in place of
  `DrawGLPolyMTex`, and "`if (!Translucent && (e->drawflags & MLS_ABSLIGHT) != MLS_ABSLIGHT
  ...) R_BlendLightmaps`"); its water (`EmitWaterPolys`) takes the same colour. Without either,
  the faces take their lightmaps as Quake's (REND-1.7). A `DRF_TRANSLUCENT` brush entity is on
  the translucent list (H2-22.4), drawn in our alpha pass. Of the world's liquids only those
  `Mod_SetDrawingFlags` marks `SURF_TRANSLUCENT`, as `Mod_LoadFaces_V29` and
  `Mod_LoadFaces_BSP2` read them, are blended at `r_wateralpha`: "`if
  (!q_strncasecmp(out->texinfo->texture->name,"*rtex078",8) ||
  !q_strncasecmp(out->texinfo->texture->name,"*lowlight",9) ) out->flags |=
  SURF_TRANSLUCENT;`"; `R_DrawWaterSurfaces` draws every other at "`glColor4f_fp (1,1,1,1)`",
  where Quake blends every liquid (REND-9.1). Source: `engine/hexen2/gl_rsurf.c`
  (`R_RenderBrushPoly`, `R_DrawWaterSurfaces`), `engine/h2shared/gl_model.c`
  (`Mod_LoadFaces_V29`, `Mod_SetDrawingFlags`).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `MLS_MASKIN`, `MLS_NONE`, `MLS_ABSLIGHT` | 7, 0, 7 | `engine/hexen2/quakedef.h` |
| `SCALE_TYPE_MASKIN`, `_UNIFORM`, `_XYONLY`, `_ZONLY` | 24, 0, 8, 16 | `engine/hexen2/quakedef.h` |
| `SCALE_ORIGIN_MASKIN`, `_CENTER`, `_BOTTOM`, `_TOP` | 96, 0, 32, 64 | `engine/hexen2/quakedef.h` |
| `DRF_TRANSLUCENT` | 128 | `engine/hexen2/quakedef.h` |
| `ColorIndex` | 0, 31, 47, 63, 79, 95, 111, 127, 143, 159, 175, 191, 199, 207, 223, 231 | `engine/h2shared/gl_vidsdl.c` |
| `ColorPercent` | 25, 51, 76, 102, 114, 127, 140, 153, 165, 178, 191, 204, 216, 229, 237, 247 | `engine/h2shared/gl_vidsdl.c` |
| `color_offsets` | `2*14*256`, 0, `1*14*256`, `2*14*256`, `2*14*256` | `engine/hexen2/gl_rmisc.c` |
| `MAX_PLAYER_CLASS`, `PORTALS_EXTRA_CLASSES` | 5, 1 | `engine/hexen2/quakedef.h` |
| `MAX_EXTRA_TEXTURES` | 156, "`255-100+1`" | `engine/h2shared/glquake.h` |

## H2-23 The status bar

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`, `engine/hexen2/sbar.c`
(`Sbar_Init`, `Sbar_Draw`, `SetChainPosition`, `DrawFullScreenInfo`, `DrawLowerBar`, `CalcAC`,
`Sbar_DrawNum`, `Sbar_DeathmatchOverlay`, `Sbar_SmallDeathmatchOverlay`, `FindColor`,
`Sbar_PuzzlePieceOverlay`, `DrawActiveRings`, `DrawActiveArtifacts`, `DrawArtifactInventory`,
`DrawBarArtifactIcon`, `DrawBarArtifactNumber`, `SB_InvChanged`, `SB_InvReset`, `Inv_Update`,
`SB_ViewSizeChanged` and the bar's commands), `engine/hexen2/cl_string.c` (`CL_LoadPuzzleStrings`,
`CL_FindPuzzleString`), `engine/h2shared/gl_draw.c` (`Draw_Init`, `Draw_Character`,
`Draw_SmallCharacter`) and `engine/h2shared/gl_screen.c` (`SCR_CalcRefdef`). Hexen II replaces
Quake's bar (HUD-1) with one that slides up from the bottom of the screen. The top half shows the
health, the manas, the armour class and the current artifact. The lower half shows the class's stats
while `+showinfo` is held. H2-18.10 reads the fields it draws.

- **H2-23.1** `Draw_Init` loads two fonts:
  - Hexen II's own 8 by 8 font is `gfx/menu/conchars.lmp`, a 256 by 128 image of 32 by 16 cells. It
    fails without it ("`gfx/menu/conchars.lmp: bad size.`" when it is another size).
  - The status bar's small font is `gfx.wad`'s `tinyfont`, 128 by 32 of 16 by 4 cells.

  Index 0 of each becomes 255, transparent. `Draw_Character` takes "`num &= 511`", skips 32, and
  finds "`row = num >> 5; col = num & 31`": its second 256 characters are a second font, which
  `Draw_String` reaches through a byte past 127 as a negative `char`. `Draw_SmallCharacter` maps a
  character below 32 or past `'_'` (except `a` to `z`, less 64) to 0, which it does not draw, and
  the rest less 32, at "`row = num >> 4; col = num & 15`".
- **H2-23.2** `Sbar_Draw` draws, in order:
  - the inventory (H2-23.4);
  - the rings in use, down the screen's right edge, 50 from it and 33 apart (turning, water, flight;
    regeneration's is commented out);
  - the tome of power, haste and invincibility in use, along the top from 50 left of the right edge,
    a column further left when a ring is shown;
  - the overlays (H2-23.6, H2-23.7);
  - the bar, moved (H2-23.3) and drawn at "`x+((vid.width-320)>>1)`",
    "`y+(vid.height-(int)BarHeight)`".

  The rings and the artifacts in use are each animated at "`frame = 1 + ((int)(cl.time * 16) &
  15)`". The bar is the three bumps at -23 and -8, then, unless H2-23.3's full-screen info replaces
  them:
  - `topbar1` and `topbar2`;
  - each mana, "`%03d`" held to 0 and `max_mana` in the small font, with its vial at
    "`26-(int)((mana*18.0)/(float)maxMana+0.5)`" when not 0;
  - the health, by `Sbar_DrawNum` (at most 3 digits, the last ones, "`x += ((digits-l)*13)/2`" when
    fewer, `num_minus` for '-', and -99 below -99);
  - the chain and gem, at "`45+((int)ChainPosition&7)`" and "`45+(int)ChainPosition`";
  - the armour class, by `CalcAC` in 2 digits;
  - the lower bar, when "`BarHeight > BAR_TOP_HEIGHT`";
  - the current artifact at 144, 3, with its count by `DrawBarArtifactNumber` (the tens of 10 or
    more 4 to the left).

  `CalcAC` adds, for each armour piece above 0, the class's `AmuletAC`, `BracerAC`, `BreastplateAC`
  or `HelmetAC`, then "`a += cl.v.armor_amulet/5`" into the `int`, cutting it at each step. A class
  outside 1 to 5 takes index 1. Its mission-pack test "`playerClass > MAX_PLAYER_CLASS -
  PORTALS_EXTRA_CLASSES`" never holds for an index of at most 4. The host loads every picture the
  bar may draw before the first frame, as `Draw_CachePic` would on each first draw.
- **H2-23.3** `BarHeight` and `BarTargetHeight` start at `BAR_TOP_HEIGHT`, 46. Each frame the bar
  moves "`delta = ((BarTargetHeight-BarHeight)*BarSpeed.value) * host_frametime`", at least 0.5,
  never past its target. `SetChainPosition` puts the gem at "`(health*195)/ maxHealth`", health held
  to 0 and the most, at once or eased at 5 times the distance a second, at least 0.5, and does
  nothing within 0.1. `SCR_CalcRefdef` runs `SB_ViewSizeChanged` whenever the view size or the
  intermission changes: "`if (cl.intermission || (scr_viewsize.integer > 110)) BarHeight =
  BarTargetHeight = 0.0-BAR_BUMP_HEIGHT; else BarHeight = BarTargetHeight = BAR_TOP_HEIGHT;`". It
  sets "`if (scr_viewsize.integer >= 110) sb_lines = 0; else sb_lines = 36;`", or 0 in an
  intermission. The view is:
  - "`size = scr_viewsize.integer > 100 ? 100.0 : scr_viewsize.integer`" of the screen, or all of it
    in an intermission;
  - at least 96 wide ("`size = 96.0 / vid.width`");
  - at most the height above `sb_lines`;
  - centred across and in that height.

  A bar below 0 at a view size of at most 120 draws `DrawFullScreenInfo` instead, at "`y =
  BarHeight-37`": the mana icons, each mana "`%03d`", the health and the current artifact at 288,
  the chain placed at once.
- **H2-23.4** `cl.inv_order` lists the artifacts held, `cnt_torch` to `cnt_invincibility`. An
  `svc_update_inv` with a bit of `SC1_INV` runs `SB_InvChanged`. The artifacts still held keep their
  order, and the new ones follow in slot order. The selection then changes in two cases:
  - A selection past the count becomes the last ("`cl.inv_count-1`", -1 for none).
  - A count with no selection selects the first.

  "`Inv_Update(true)`" runs in either case, and when the selected artifact is gone. The start then
  becomes 0 for a count of at most 1. It becomes the selection when it is past the count, or when
  the selection is 6 icons or more after it. `Inv_Update` sends, when the inventory is open or
  forced, "`cl.v.inventory = cl.inv_order[cl.inv_selected] + 1`" (0 with nothing) as
  `clc_inv_select` with the next move, and unforced closes it. `DrawArtifactInventory` closes the
  inventory through "`Inv_Update(false)`" past "`InventoryHideTime`" or with nothing held. While it
  is open, it draws up to 6 icons 33 apart from 64, at -37, or at "`BarHeight-34`" below 0. They
  start from "`(cl.inv_startpos + i) % cl.inv_count`". `artisel` is at 9, -12 over the selected one.
  Each icon has its count. `CL_ClearState`'s `SB_InvReset` empties and closes it.
- **H2-23.5** `DrawLowerBar` draws `btmbar1` and `btmbar2` at 46. For the class (`cl_playerclass`, 1
  outside 1 to 5 and for the mission pack's class without the pack) it then draws:
  - its name;
  - "`int`", "`wis`", "`dex`", "`str`" and "`lvl`" in "`%02d`" and "`exp`" in "`%06d`";
  - "`abilities`", and the abilities its flags hold (`FL_SPECIAL_ABILITY1` and `2`), from
    `strings.txt` line "`ABILITIES_STR_INDEX+(playerClass-1)*2`" and the next, when "`i+1 <
    host_string_count`";
  - its portrait, `cport<class>`;
  - each armour piece held, with "`+%d`";
  - each ring held, with its health bar "`26 * (ringhealth/(float)100)`" wide, the health at most
    100;
  - the puzzle pieces held, four to a row from 194, 31 apart, at 51 and 82.
- **H2-23.6** `+showdm` in deathmatch draws `Sbar_DeathmatchOverlay`. The overlay is
  `gfx/menu/title8.lmp` centred, then each named player by frags, from y 62 down, 10 apart, while
  "`y+10 < vid.height`". Each row starts at "`x = ((vid.width - 320)>>1) + 80`" and has:
  - two fills 40 by 4 in the player's colours;
  - the frags, "`%3i`" in characters;
  - character 130, 12 to the left of the king of the hill, and 12, 8 to the left of the viewer;
  - the name, at 64.

  Without `+showdm`, `dm_mode` not 0 draws `Sbar_SmallDeathmatchOverlay`, "`if (DMMode.integer > 2)
  DMMode.integer = 2;`":
  - With 1 it draws up to 8 players from 46 down, at 10.
  - With 2 it draws up to 4 from "`vid.height - BAR_TOP_HEIGHT`", and only when "`if (BarHeight !=
    BAR_TOP_HEIGHT)`" fails.

  The fills are 28 by 4, the viewer's frags are in the font's second half, and the king's mark is at
  30. `FindColor` gives class 0 the colours 0. Any other class takes the last index that its shirt
  and trouser rows of `gfx/player.lmp` mark. The colour is the chosen colour's entry there, or the
  mark itself for colour 0 or over 10. With no index marked, the caller's last colours stay.
- **H2-23.7** `CL_LoadPuzzleStrings` reads `puzzles.txt`: "`j = atoi(puzzle_strings)`", nothing
  below 1, at most 256; after the first line it reads "`while (count <= j)`" lines of a short name,
  spaces or tabs and a full name, its trailing spaces cut, skipping a line with no full name.
  `CL_FindPuzzleString` matches the short name with "`q_strcasecmp`". `+showdm` out of deathmatch
  draws `Sbar_PuzzlePieceOverlay`. Each piece held is 32 apart from 40:
  - The first 4 are at 10, with the full name at 45 ("`Unknown`" when not listed, at most 39 bytes).
  - The rest are at "`310-32`", with the name below, ending at "`310-32-3`".
- **H2-23.8** `Sbar_Init` adds these client commands:
  - `+showinfo` raises the bar to `BAR_TOTAL_HEIGHT`, 144, with `misc/barmovup.wav`, but not while
    held or in an intermission.
  - `-showinfo` goes back to H2-23.3's rest, with `misc/barmovdn.wav`.
  - `+showdm` and `-showdm`.
  - `invleft` and `invright`, with an artifact and out of an intermission, open a closed inventory.
    With it open they move the selection, scrolling the 6 icons at either end. They hide it 4
    seconds later, "`INVENTORY_DISPLAY_TIME`", with `misc/invmove.wav`.
  - `invuse` sends the selection and closes, "`in_impulse = 23`", `misc/invuse.wav`.
  - `invdrop` does the same with 44 and no sound.
  - `invoff` closes.
  - `toggle_dm` takes `dm_mode`'s integer 0, 1, 2 round, the setting unchanged.

  It adds the settings `barspeed` 5, `dm_mode` 1, `sbtrans` 0 and `dmtrans` 0, the last three
  archived. `sbtrans` and `dmtrans` set `trans_level`, which the GL build does not read.
  `ShowInfoDown_f`'s "`cls.state < ca_connected`" never holds here: a client is a connection. We
  advance the bar's state while the console covers the screen, where "`if (scr_con_current ==
  vid.height) return;`" does not; a split-screen seat plays no bar sound.
- **H2-23.9** `Draw_Init` loads the backtile from `gfx/menu/backtile.lmp`, failing without it
  ("`Draw_PicCheckError (p, \"gfx/menu/backtile.lmp\");`"), not from `gfx.wad`.
  `SCR_TileClear` on a screen wider than 320, "`if (vid.conwidth > 320)`", tiles left and
  right of a narrower view to "`vid.height`", and above and below the view always, the row
  below to "`vid.height - (r_refdef.vrect.height + r_refdef.vrect.y)`": under the bar too,
  whose sides `Sbar_Draw` does not clear. At 320 it stops at "`vid.height - sb_lines`" with
  "`if (r_refdef.vrect.y > 0)`" around the top and bottom rows, as Quake's does (VIEW-6.7).
  The rectangles' sizes follow the look as VIEW-6.7's do. Source:
  `engine/h2shared/gl_draw.c` (`Draw_Init`), `engine/h2shared/gl_screen.c` (`SCR_TileClear`).
- **H2-23.10** `Draw_Init` loads the console's background from `gfx/menu/conback.lmp`, failing
  without it ("`Draw_PicCheckError (p, \"gfx/menu/conback.lmp\");`"), not Quake's
  `gfx/conback.lmp`, which Hexen II's paks do not have; the software build's
  `Draw_ConsoleBackground` reads the same file (`Draw_CachePic ("gfx/menu/conback.lmp")`). It
  is drawn as Quake's is, at the look's alpha (CON-3.2, REND-13.10). Source:
  `engine/h2shared/gl_draw.c` (`Draw_Init`), `engine/h2shared/draw.c`
  (`Draw_ConsoleBackground`).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BAR_TOP_HEIGHT`, `BAR_BUMP_HEIGHT`, `BAR_TOTAL_HEIGHT` | 46, 23, "`BAR_TOP_HEIGHT+BAR_BOTTOM_HEIGHT`" (98) | `engine/hexen2/sbar.c` |
| `INVENTORY_DISPLAY_TIME`, `INV_MAX_ICON` | 4, 6 | `engine/hexen2/sbar.c` |
| `MAX_INVENTORY` | 15 | `engine/hexen2/quakedef.h` |
| `ABILITIES_STR_INDEX` | 400 | `engine/hexen2/quakedef.h` |
| `AmuletAC`, `BracerAC`, `BreastplateAC`, `HelmetAC` | 8 4 2 6 6, 6 8 4 2 2, 2 6 8 4 4, 4 2 6 8 8 | `engine/hexen2/sbar.c` |
| `RING_FLIGHT`, `RING_WATER`, `RING_TURNING` | 1, 2, 8 | `engine/hexen2/sbar.c` |
| `ART_HASTE`, `ART_INVINCIBILITY`, `ART_TOMEOFPOWER` | 1, 2, 4 | `engine/hexen2/quakedef.h` |
| `FL_SPECIAL_ABILITY1`, `FL_SPECIAL_ABILITY2` | 4194304, 8388608 | `engine/hexen2/server.h` |
| `SC1_INV` | `0x01fffc00` | `engine/hexen2/protocol.h` |

## H2-24 Text on the screen

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`,
`engine/h2shared/gl_screen.c` (`FindTextBreaks`, `SCR_DrawCenterString`,
`SCR_CheckDrawCenterString`, `UpdateInfoMessage`, `Plaque_Draw`, `Info_Plaque_Draw`,
`I_Print`, `SB_IntermissionOverlay`, `SCR_UpdateScreen`), `engine/hexen2/cl_string.c`
(`CL_LoadInfoStrings`, `CL_GetInfoString`), `engine/hexen2/cl_input.c` (`IN_infoPlaqueDown`,
`IN_infoPlaqueUp`), `engine/hexen2/cl_inlude.c` (`CL_SetupIntermission`),
`engine/hexen2/cl_demo.c` (`CL_PlayDemo_f`, `CL_StopPlayback`), `engine/hexen2/cl_parse.c`
(`CL_ParseServerMessage`'s `svc_print`), `Bottom_Plaque_Draw` and
`engine/hexen2/menu.c` (`M_Print`), `engine/hexen2/console.c` (`Con_Print`). Hexen II lays its centre print, its plaques and its
intermission stories out on a 40 by 25 grid of the 320 by 200 screen, centred on a larger
one, each message broken into lines by one function. The GL build is the authority:
`h2config.h` sets `FULLSCREEN_INTERMISSIONS`.

- **H2-24.1** `FindTextBreaks (message, Width)` breaks a message into at most 27 lines, "`#define
  MAXLINES 27`". A line ends "`if (pos-start >= Width || message[pos] == '@' || message[pos] ==
  0)`":
  - At an `@` or the message's end it ends there. The `@` is not shown and the next line starts
    after it.
  - A full line ends at its last space, which is dropped. With no space it ends where it is, keeping
    every character.

  The 27th line ends the breaking, "`if (lines == MAXLINES) return;`". An empty message is one empty
  line.
- **H2-24.2** `SCR_DrawCenterString` breaks the centre print at 38 and prints its lines from
  "`by = (25-lines) * 8 / 2 + ((vid.height - 200)>>1)`", each at "`bx = (40-strlen(temp)) *
  8 / 2`" across the 320 columns centred on the screen, with `M_Print`, whose characters are
  in the font's second half, "`((unsigned char)(*str))+256`". `SCR_CheckDrawCenterString`
  draws it only while "`scr_centertime_off`" is above 0 and "`Key_GetDest() == key_game`".
- **H2-24.3** `Plaque_Draw (plaquemessage, false)`, drawn after the bar, draws nothing for an
  empty message, "`if (!*message) return;`", or while the console fills the screen; else it
  breaks the message at 26, "`#define PLAQUE_WIDTH 26`", draws "`M_DrawTextBox (32, by - 16,
  PLAQUE_WIDTH + 4, lines + 2)`" with `by` as H2-24.2's, and prints the lines as H2-24.2
  does. The message is the `strings.txt` line `svc_plaque` set (H2-18.9).
- **H2-24.4** With the mission pack, `CL_LoadInfoStrings` reads `infolist.txt`, a `Host_Error`
  without it ("`couldn't load infolist.txt`") or with no line end in it ("`no string lines found`").
  The first line end of the file, `\r` or `\n`, ends each line; each other line end moves the next
  line's start one byte on, "`start++`", so CR LF and LF CR lines read whole. `+infoplaque` sets
  `info_up` only "`if (Key_GetDest() == key_game)`"; `-infoplaque` clears it wherever the keys go.
  While it is up, `UpdateInfoMessage` builds "`Objectives:`". For each bit set of `cl.info_mask`,
  then `cl.info_mask2`, it adds "`@@`" and the line of that bit, the second mask's from line 32. The
  message is at most 1023 bytes. `Info_Plaque_Draw` draws it unless "`!info_string_count ||
  !*message`". It is broken at 30, "`PLAQUE_WIDTH+4`", with 27 lines cut to 26 ("`line overflow
  error`"), in "`M_DrawTextBox (15, by - 16, PLAQUE_WIDTH + 4 + 4, lines + 2)`". `CL_GetInfoString`
  indexes the lines unchecked; a bit past the file's lines adds its "`@@`" and nothing else here.
- **H2-24.5** In an intermission `SCR_UpdateScreen` draws `SB_IntermissionOverlay`, then the console
  and the menu, with no bar, centre print or plaque. In deathmatch it is `Sbar_DeathmatchOverlay`
  (H2-23.6). Otherwise the intermission's picture is drawn over the whole screen. It is
  `Draw_CachePicNoTrans`'s, with its transparent index 255 drawn as 31. The message is
  "`Host_GetString (cl.message_index)`". One past `strings.txt`'s lines is a `Host_Error`
  ("`Intermission string #%d not available (host_string_count: %d)`"). It is printed 20 characters a
  second since the level was completed, "`elapsed = (cl.time - cl.completed_time) * 20`", less 50
  with `INTERMISSION_PRINT_DELAY` and not below 0. It is broken at 38, from "`by = 16`" with
  `INTERMISSION_PRINT_TOPMOST` else "`(25-lines) * 8 / 2`", each line cut to the characters left and
  centred as H2-24.2's. `I_Print` moves the lines down "`((vid.height - 200)>>1)`" unless
  `INTERMISSION_PRINT_TOP` or `_TOPMOST`, and adds 256 to each character unless
  `INTERMISSION_PRINT_WHITE`. Once every line is out, a screen with a lasting time whose characters
  left reach "`20*cl.lasting_time`" sets up the next, "`CL_SetupIntermission
  (cl.intermission_next)`", from that frame's time. `INTERMISSION_NOT_CONNECTED` and
  `INTERMISSION_NO_MESSAGE` are the menu's, never a server's. With `FULLSCREEN_INTERMISSIONS` the GL
  build does not draw the view under the deathmatch scores; we draw the scores over the last view.
- **H2-24.6** With the mission pack, `CL_PlayDemo_f` plays the demo named `t9` as its intro,
  "`if (q_strcasecmp(name, \"t9\") == 0) intro_playing = true;`", the name compared as typed,
  before "`.dem`" is added. While it plays `svc_print` is read and dropped, "`if
  (intro_playing) { MSG_ReadString (); break; }`", and `SCR_CheckDrawCenterString` draws the
  centre print with `Bottom_Plaque_Draw`: nothing for an empty one, else broken at 26 from
  "`by = (((vid.height) / 8) - lines - 2) * 8`" in H2-24.3's box and lines. `CL_ClearState`
  keeps it. `CL_StopPlayback` ends it, "`if (intro_playing) M_ToggleMenu_f();`", for a demo
  that ends, is stopped, or gives way to another.
- **H2-24.7** `Con_Print` (`engine/hexen2/console.c`) keeps the console's text in shorts,
  `con->text[...] = c | mask | con_ormask`:
  - A first byte of 1 or 2 is not printed. It sets "`mask = 256;  // go to colored text`" on every
    character after it, the second half of the 512-character font (H2-23.1). Quake's sets the high
    bit (CON-1.2).
  - A byte past 127 is kept as it is, in the first half.
  - 1 plays "`S_LocalSound ("misc/comm.wav"); // play talk wav`" in place of Quake's
    `misc/talk.wav`.

  The console and its notify lines draw each character with `Draw_Character`, so a coloured one is
  drawn as `ch + 256`. `con_ormask` is 0 throughout.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `MAXLINES` | 27 | `engine/h2shared/gl_screen.c` |
| `PLAQUE_WIDTH` | 26 | `engine/h2shared/screen.h` |
| `MAX_INFO` | 1024 | `engine/h2shared/gl_screen.c` |
| `INTERMISSION_PRINT_TOP`, `_TOPMOST`, `_WHITE`, `_DELAY` | 8, 16, 32, 64 | `engine/hexen2/client.h` |

## H2-25 The view

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`,
`engine/hexen2/view.c` (`V_DriftPitch`, `V_DriftRoll`, `V_CalcViewRoll`, `V_BoundOffsets`,
`V_CalcIntermissionRefdef`, `V_CalcRefdef`, `V_RenderView`, `V_Init`, `V_ParseDamage`,
`V_CalcPowerupCshift`, `V_CalcBlend`, `V_DarkFlash_f`, `V_WhiteFlash_f`),
`engine/hexen2/gl_rmain.c` (`R_DrawViewModel`), `engine/h2shared/gl_draw.c` (`Draw_Crosshair`,
`GL_LoadPixmap`) and `engine/h2shared/gl_screen.c` (`SCR_UpdateScreen`, `SCR_CalcRefdef`). Hexen II's view is
Quake's (VIEW-1 to VIEW-6) but where it reads the player's edict as `svc_update_inv` sent it,
`cl.v` (H2-18), and where its code differs; this section lists each difference.

### Behaviour

- **H2-25.1** The view is a dead player's, its roll 80, by "`if (cl.v.health <= 0)`", the
  float `svc_update_inv` sent, not `STAT_HEALTH`, which Hexen II's server never sends.
- **H2-25.2** `R_DrawViewModel` draws no weapon "`if ((cl.v.health <= 0) ||
  (chase_active.integer) || ... (!r_drawviewmodel.integer) || (!r_drawentities.integer))`";
  the invisibility test Quake has is commented out, "`//rjr (cl.items & IT_INVISIBILITY) ||`",
  so the weapon shows while invisible.
- **H2-25.3** `V_DriftPitch` forgets the drift, "`cl.driftmove = 0; cl.pitchvel = 0;`", "`if
  (!cl.onground || cl.v.movetype == MOVETYPE_FLY || cl.v.movetype == MOVETYPE_NOCLIP ||
  cls.demoplayback)`", and while no drift is on counts a move from "`fabs(cl.cmd.forwardmove)
  < (cl.v.hasted*cl_forwardspeed.value)-10`" rather than Quake's `cl_forwardspeed`.
- **H2-25.4** `V_CalcRefdef` runs both drifts only "`if (!cl.v.cameramode)`": `V_DriftPitch` runs,
  then `V_DriftRoll`. `V_DriftRoll` moves `cl.viewangles[ROLL]` toward `cl.idealroll` as
  `V_DriftPitch` moves the pitch toward `cl.idealpitch`:
  - It moves by `host_frametime * cl.rollvel`. `cl.rollvel` then grows by `host_frametime *
    v_centerrollspeed.value` (default 125).
  - A move that would pass the gap is cut to it, and `cl.rollvel` zeroed.
  - `cl.rollvel` is also zeroed "`if (!delta)`".

  It returns at once "`if (cl.v.movetype == MOVETYPE_NOCLIP || cls.demoplayback)`", not in the air.
- **H2-25.5** `V_CalcRefdef` has no bob while flying, "`if (cl.v.movetype != MOVETYPE_FLY) bob
  = V_CalcBob (); else // no bobbing when you fly bob = 1;`": the eye and the weapon are
  raised 1.
- **H2-25.6** `V_CalcIntermissionRefdef` puts the eye at the view height, "`r_refdef.vieworg[2]
  += cl.viewheight;`", which Quake's does not.
- **H2-25.7** `V_BoundOffsets` keeps the eye from 0 to 86 above the entity, "`ent->origin[2] -
  0`" and "`ent->origin[2] + 86`", the player's origin being at its feet, where Quake's keeps it
  from 22 below to 30 above. The weapon is lifted 1 "`if (scr_viewsize.integer >= 110)`",
  else 2, 1 and 0.5 at exactly 100, 90 and 80, by the size's integer.
- **H2-25.8** `V_RenderView` draws one view: Hexen II has no `lcd_x` or `lcd_yaw` second view
  (VIEW-6.8).
- **H2-25.9** `V_CalcRefdef` gives the weapon the player's power-up light each frame: "`if
  ((ent->drawflags & MLS_MASKIN) == MLS_POWERMODE) view->drawflags = (view->drawflags &
  MLS_MASKOUT) | MLS_POWERMODE; else view->drawflags = (view->drawflags & MLS_MASKOUT) | 0;`",
  so the model light style `svc_set_view_flags` sets on the weapon (H2-18.9) is replaced by
  none or the power mode before it is drawn.
- **H2-25.10** `V_CalcPowerupCshift` reads `(int)cl.v.artifact_active`, not `cl.items`: "`if
  ((int)cl.v.artifact_active&ARTFLAG_DIVINE_INTERVENTION)`" sets the bonus shift white at 256. The
  power-up shift is then the first of these that is active, or else
  "`cl.cshifts[CSHIFT_POWERUP].percent = 0;`":
  - "`ARTFLAG_FROZEN`", 20, 70, 255 at 65;
  - "`ARTFLAG_STONED`", 205, 205, 205 at 11000;
  - "`ART_INVISIBILITY`", 100, 100, 100 at 100;
  - "`ART_INVINCIBILITY`", 255, 255, 0 at 30.
- **H2-25.11** `V_CalcBlend` sets a shift's percent to 80 for good when it is over 10000,
  "`if (cl.cshifts[j].percent > 10000) { // Set percent for grayscale cl.cshifts[j].percent =
  80; }`", and folds the shifts as Quake's does (VIEW-4.6) but with no `gl_cshiftpercent`:
  "`a2 = cl.cshifts[j].percent / 255.0;`".
- **H2-25.12** `V_Init` adds two commands beside `bf`, "`Cmd_AddCommand ("df",
  V_DarkFlash_f);`" and "`Cmd_AddCommand ("wf", V_WhiteFlash_f);`", which set the bonus shift
  black and white at 255. A server's stuffed `df` or `wf` runs them; Quake's client has neither
  and hands the line on (CLIENT-1.8).
- **H2-25.13** `V_ParseDamage` normalizes the damage's direction with "`VectorNormalizeFast
  (from);`", `Q_rsqrt`'s (H2-19.11), where Quake's uses `VectorNormalize`.
- **H2-25.14** `SCR_UpdateScreen` draws the crosshair "`if (crosshair.integer &&
  !cls.demoplayback)`", so none while a demo plays. `Draw_Crosshair` reads the setting's
  integer: at "`crosshair.integer == 2`" the cross, its 32 by 32 pixmap `cs_data` drawn 16 by
  16 from `(x - 7, y - 7)` to `(x + 9, y + 9)` in "`d_8to24table[(byte)
  crosshaircolor.integer]`", else "`Draw_Character (x - 4, y - 4, '+');`", where `x` and `y`
  are the view's centre plus `cl_crossx.value` and `cl_crossy.value`. `crosshaircolor`
  defaults to 75, "`{"crosshaircolor", "75", CVAR_ARCHIVE}; // 79 seemed too bright`", and
  it, `cl_crossx` and `cl_crossy` are archived.
- **H2-25.15** `viewsize` defaults to 110, "`cvar_t scr_viewsize = {"viewsize", "110",
  CVAR_ARCHIVE};`" (`gl_screen.c`), where Quake's is 100, so a new player sees the small
  full-screen bar (H2-23.3). `SCR_CalcRefdef` bounds it from 30 to 130 and `fov` from 10 to
  170, each by its `integer`: "`if (scr_viewsize.integer < 30) Cvar_SetQuick (&scr_viewsize,
  "30"); else if (scr_viewsize.integer > 130) Cvar_SetQuick (&scr_viewsize, "130");`", so 130.5
  stands and 29.5 is 30.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `v_centerrollspeed` | 125 | `engine/hexen2/view.c` |
| `MOVETYPE_FLY`, `MOVETYPE_NOCLIP` | 5, 8 | `engine/hexen2/server.h` |
| `MLS_MASKIN`, `MLS_MASKOUT`, `MLS_POWERMODE` | 7, 248, 2 | `engine/hexen2/quakedef.h` |
| `ART_INVINCIBILITY`, `ART_INVISIBILITY` | 2, 8 | `engine/hexen2/quakedef.h` |
| `ARTFLAG_FROZEN`, `ARTFLAG_STONED`, `ARTFLAG_DIVINE_INTERVENTION` | 128, 256, 512 | `engine/hexen2/quakedef.h` |
| `crosshaircolor` | 75 | `engine/hexen2/view.c` |

## H2-26 The host's start

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`,
`engine/hexen2/host.c` (`Host_Init`) and `gamecode/res/h2/hexen.rc`. Our host's own files are
INPUT-3 and INPUT-4's; these statements say where Hexen II's differ.

- **H2-26.1** Hexen II's host starts by running `hexen.rc`, not `quake.rc`: `Host_Init` has
  "`if (cls.state != ca_dedicated) { Cbuf_InsertText ("exec hexen.rc\n");`". The host runs it
  where INPUT-3.7 runs `exec quake.rc`. The script is the game directory's: Hexen II ships it
  as a loose `Hexen.rc` in `data1`, found whatever its case (FS-3.7), which runs "`exec
  default.cfg`", "`exec config.cfg`", "`exec autoexec.cfg`", "`menu_main`" and "`stuffcmds`" in
  that order, as uHexen2's `gamecode/res/h2/hexen.rc` does; the mission pack's own
  `portals/hexen.rc` runs `menu_main` last, after `stuffcmds`. A windowed host so opens the
  main menu at its start.
- **H2-26.2** Hexen II's configuration is a file of its own, `quakec-engine-hexen2.cfg` in the
  host's config directory (INPUT-4.5), `config.cfg` to its console. A configuration is one
  game's bindings and settings: Hexen II's `default.cfg` binds commands Quake's console does
  not have (`+crouch`, `invuse`, `+showinfo`), and a file shared with Quake would hand each
  game the other's `unbindall` and bindings.
- **H2-26.3** **Withdrawn** 2026-12-11: it held the host's bindings to a look with a native 2D
  layer, and uHexen2's look has GLQuake's 640-wide one (H2-28.4). Replaced by H2-26.9.
- **H2-26.4** **Withdrawn** 2026-12-11: Hexen II's menu is ported; replaced by H2-27.
- **H2-26.5** **Withdrawn** 2026-12-11: it said this host has no MIDI driver; replaced by
  H2-26.10.
- **H2-26.10** `bgmtype` chooses the music: "`cvar_t bgmtype = {"bgmtype", "cd", CVAR_ARCHIVE};
  // cd or midi`" (`engine/h2shared/snd_dma.c`). `CL_ParseServerMessage`
  (`engine/hexen2/cl_parse.c`) reads `svc_cdtrack` as "`if (q_strcasecmp(bgmtype.string,"cd")
  != 0) CDAudio_Stop (); ... else CDAudio_Play ((byte)cl.cdtrack, true);`" and
  `svc_midi_name` as "`if (q_strcasecmp(bgmtype.string,"midi") != 0) BGM_Stop(); else
  BGM_PlayMIDIorMusic(cl.midi_name);`". The CD (`CDAudio_*`) and the background music
  (`BGM_*`) are apart, so `BGM_Stop` leaves a CD track playing and `CDAudio_Stop` a song: the
  server sends `svc_cdtrack` and then `svc_midi_name` (`SV_SendServerinfo`, `sv_main.c`), and
  under the default `cd` the track plays on. This host's CD is the CD image or a track's file
  (SND-6.4, RRE-3.5), played as `BGM_PlayCDtrack` plays one, and its songs as H2-18.15 and
  H2-18.16 play them. A change to `bgmtype` takes the next message; leaving the main menu after one
  runs `BGM_RestartMusic` (`menu.c`): "`if (q_strcasecmp(bgmtype.string,"midi") == 0) {
  CDAudio_Stop(); BGM_PlayMIDIorMusic(cl.midi_name); } else if
  (q_strcasecmp(bgmtype.string,"cd") == 0) { BGM_Stop(); CDAudio_Play ((byte)cl.cdtrack,
  true); } else { CDAudio_Stop(); BGM_Stop(); }`".
- **H2-26.6** The host also reads a track's file from `music/` at the install's root, after the
  search path and with its case ignored. This is the host's own, not uHexen2's, whose
  `BGM_PlayCDtrack` reads the search path only. The GOG release of Hexen II keeps the CD's tracks in
  `music/Track02.ogg` to `Track17.ogg`, outside `data1`, where no game directory reaches them. The
  mission pack's are in `portals/music/`. Quake and QuakeWorld read the search path only (RRE-3.5).
- **H2-26.7** Hexen II's `stuffcmds` reads the command line a word at a time (`Cmd_StuffCmds_f`,
  `engine/h2shared/cmd.c`), not as PHYS-13.13's one string. A word starting with `+` is a command
  without the `+`, separated from the one before by a space, "`if (com_argv[i][0] != '+')
  continue;`". Its arguments are the words after it until one starting with `+` or `-`: "`if
  (com_argv[i][0] == '+' || com_argv[i][0] == '-') { strcat (text, "\n"); --i; break; }`". A `-`
  inside an argument, as in `+map e1m1-test`, so stays. Each command ends in a line feed, and the
  text goes before the rest of the buffer; there is no usage check. The mission pack's `hexen.rc`
  runs it before `menu_main` and `data1`'s after (H2-26.1), so `+_cl_playerclass 1` after `--` sets
  the class before the first map.
- **H2-26.8** Hexen II's `Host_Error` (`engine/hexen2/host.c`) is id's (PHYS-13.14): "`Con_Printf
  ("%s: %s\n", __thisfunc__, string);`" prints `Host_Error: ` and the message, "`if (sv.active)
  Host_ShutdownServer (false);`" and "`CL_Disconnect ();`" follow, and the host goes on. So a
  mission pack level started with `_cl_playerclass` 0, whose `worldspawn` objerrors "You must
  choose a playerclass!", leaves the host at its console and the menu `hexen.rc` opened
  (H2-26.1), where the class is chosen.
- **H2-26.9** Under QuakeSpasm's look and uHexen2's (INPUT-3.5, H2-28), every look but GLQuake's,
  Hexen II's `default.cfg` is the game's own followed by the host's bindings: "`bind w +forward`",
  "`bind s +back`", "`bind a +moveleft`", "`bind d +moveright`", "`bind e +moveup`", "`bind z
  +movedown`", "`bind SPACE +jump`", "`bind c +crouch`", "`bind MOUSE1 +attack`" and "`+mlook`".
  They take the keys the game's file binds otherwise ("`bind a +lookup`", "`bind d +moveup`", "`bind
  z +lookdown`", "`bind c +movedown`", "`bind SPACE +crouch`"), as QuakeSpasm's look moves Quake's
  movement to W, A, S and D (INPUT-3.5). Mouse look stands for the two look keys. Rising and sinking
  keep a key each. Every other binding of the game's stays: the arrows, the inventory, the weapons,
  the status bar's keys and `\`'s "`impulse 44`", which drops an item. Under GLQuake's look the
  game's `default.cfg` is read alone.

## H2-27 The menus

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`,
`engine/hexen2/menu.c` (`M_ToggleMenu_f`, `M_BuildBigCharWidth`, `M_DrawBigCharacter`,
`ScrollTitle`, the menus' `_f`, `_Draw` and `_Key` functions, `M_Init`),
`engine/h2shared/draw.c` (`Draw_BigCharacter`, `Draw_PicCropped`), `engine/hexen2/cl_inlude.c`
(`CL_SetupIntermission`), `engine/hexen2/keys.c` (`Key_Event`), `engine/hexen2/cl_main.c`
(`CL_Disconnect`), `engine/h2shared/screen.c` (`SCR_UpdateScreen`), `engine/h2shared/bgmusic.c`
and `engine/hexen2/host_cmd.c`. These statements replace Quake's menus (MENU) for Hexen II;
what they do not mention is Quake's.

- **H2-27.1** The big font is `gfx/menu/bigfont2.lmp`, or the old demo's `gfx/menu/bigfont.lmp`
  without it: 20 pixel cells, eight to a row, holding `A` to `Z` and then `/`. `M_BuildBigCharWidth`
  measures, for each pair, how far the first moves the second on. This is the first's widest inked
  column plus one (`biggestX++`), less one for each step the two can close. They close until some
  row of the 19 measured keeps less than 15 pixels between the first's last ink and the second's
  first ("`if (After[ypos] - Before[ypos] >= 15) break;`"). A row with no ink counts as 20 ("`memset
  (After, 20, sizeof(After));`"). `M_DrawBigCharacter` returns 32 for a space. For any other
  character it does not have it returns 0 and draws nothing. It draws the rest. It then returns 0
  when the next is not one it has, and the measured width otherwise, 3 more for `C` before `P`: "`if
  (num == (int)'C'-65 && numNext == (int)'P'-65) add = 3;`". A string is drawn from `x` plus
  `(vid.width - 320)>>1`, moving on by each return. The widths are the host's own, measured when the
  font loads; uHexen2 also writes them to `gfx/menu/fontsize.lmp`, which the host does not.
- **H2-27.2** Each menu's title slides down from above the screen, and so does the plaque
  `gfx/menu/hplaque.lmp` beside it (`ScrollTitle`):
  - The title moves down by "`delta = ((TitleTargetPercent-TitlePercent)/0.5)*host_frametime;`", at
    least 0.004 a frame.
  - The title moves up by `/0.15`, at least 0.02.
  - The plaque moves down by `/.15`, at least 0.02.

  A title switch first takes the old title up ("`if (q_strcasecmp(LastName,name) != 0 &&
  TitleTargetPercent != 0) TitleTargetPercent = 0;`") and shows the new one, from the next frame,
  once it is up. Each picture is drawn at `height * percent - height`, cropped at the screen's top,
  the title centred on the 320 wide menu and the plaque at x 10, which the keys menu leaves out. The
  title is placed at "`finaly = ((float)p->height * TitlePercent) - p->height;`", the whole float
  difference made an `int`, toward zero. They move once a host frame, by `host_frametime`; a view
  frame no host frame ran in draws them where they are. `togglemenu` and Escape in the game open the
  main menu with both from the top: "`LogoPercent = TitlePercent = 0;`".
- **H2-27.3** The main menu (`gfx/menu/title0.lmp`) draws "SINGLE PLAYER", "MULTIPLAYER",
  "OPTIONS", "HELP" and "QUIT" in the big font at `(72, 60 + n * 20)`, and the cursor,
  `gfx/menu/menudot<f+1>.lmp` with "`f = (int)(realtime * 10)%8;`", at `(43, 54 + cursor *
  20)`. The arrows move it round with `raven/menu1.wav`; Enter opens the single player
  menu, the options, the help or the quit screen; the menus' Enter sound is
  `raven/menu2.wav`. Escape closes the menus, and when the options changed `bgmtype` it
  restarts the music: "`if (old_bgmtype[0] != 0 && strcmp(old_bgmtype,bgmtype.string) != 0)
  BGM_RestartMusic ();`" (H2-26.10), comparing `bgmtype`'s text alone, so `bgm_extmusic`
  changed by itself does not restart it. Multiplayer stays in the main menu, as Quake's (MENU-2.4).
- **H2-27.4** The single player menu (`gfx/menu/title1.lmp`, "`Cvar_Set ("timelimit", "0");`" when
  it opens) draws "NEW GAME", "LOAD" and "SAVE", and with the mission pack "NEW MISSION", "LOAD",
  "SAVE", "OLD MISSION" and "VIEW INTRO". A new game or mission, or the old mission, asks "Are you
  sure you want to\nstart a new game?\n" when a level runs, and stops on No ("`case 0: ... case
  3:`", the first marking the mission pack's game). It then runs `disconnect` when a level runs,
  "`maxplayers 1`", "`coop 0`" and "`deathmatch 0`", and opens the class menu. "VIEW INTRO" runs
  "`playdemo t9`". Escape returns to the main menu.
- **H2-27.5** The class menu (`gfx/menu/title2.lmp`) draws the class names, "PALADIN",
  "CRUSADER", "NECROMANCER", "ASSASSIN", and with the mission pack "DEMONESS", the portrait
  `gfx/cport<n>.lmp` at `(251, 75)` and `gfx/menu/frame.lmp` at `(242, 54)`. Enter runs
  "`playerclass %d`" with the class's number and opens the difficulty menu, or, opened by the
  console's `menu_class` ("`Cmd_AddCommand ("menu_class", M_Menu_Class2_f);`"), closes the
  menus. Escape returns to the single player menu; any key but the arrows, Enter and Escape
  closes the menus.
- **H2-27.6** The difficulty menu (`gfx/menu/title5.lmp`) draws the class's four names of the
  skills (`DiffNames`), the class `cl_playerclass`, kept within the classes the game has.
  Enter sets `skill` to the row and closes the menus; then "`Cbuf_AddText ("wait\n");`" and
  "`Cbuf_AddText ("map demo1\n");`", or for the mission pack's new game
  `M_NewMissionPackGame`: "`CL_SetupIntermission (12);`", which sets "`cl.completed_time =
  realtime; cl.message_index = 561; cl.intermission_flags =
  INTERMISSION_NOT_CONNECTED|INTERMISSION_NO_MENUS; cl.intermission_pic =
  "gfx/end-3.lmp";`". Its text counts from the host's clock, not the level's: "`if
  (cl.intermission_flags & INTERMISSION_NOT_CONNECTED) elapsed = (realtime -
  cl.completed_time) * 20;`", and it hides the console and the menus: "`if (!(cl.intermission_flags
  & INTERMISSION_NO_MENUS)) { SCR_DrawConsole(); M_Draw(); }`". Any key going down but Escape
  then starts the mission: "`if (cl.intermission == 12 && down) { Cbuf_AddText ("map
  keep1\n"); }`", which `Key_Event` reaches only after it has sent Escape to the menus and
  returned.
  Escape returns to the class menu.
- **H2-27.7** The load and save menus (`gfx/menu/load.lmp`, `gfx/menu/save.lmp`) list the
  slots at `(16, 60 + 8 * n)` with the line cursor at x 8. A slot is the comment of
  `s<n>/info.dat` when "`fscanf(f, "%i\n", &version)`" and "`fscanf(f, "%79s\n", name)`" both
  read and `version` is `SAVEGAME_VERSION`, 5, each `_` shown as a space; else "--- UNUSED
  SLOT ---". The slots are in the game directory, `data1` with no other game directory
  given (`H2_GAMENAME`). The save menu opens only with a level running, outside an intermission, on one
  slot. Enter loads with "`load s%i`" a slot that loads, or saves with "`save s%i`"; Delete
  on a slot that loads asks "Are you sure you want to\ndelete this saved game?\n" and on Yes
  deletes the slot's directory and lists the slots again. Escape returns to the single
  player menu.
- **H2-27.8** **Withdrawn** 2026-12-11: it said this host has no MIDI, so MIDI ONLY played
  nothing; replaced by H2-27.14.
- **H2-27.14** The options menu (`gfx/menu/title3.lmp`) is the software build's (`M_Options_Draw`):
  each label right-aligned to 22 columns from x 16, the sliders, the music type and the checkboxes
  at x 220, the cursor at x 200, and no video row: "`if (options_cursor == OPT_VIDEO &&
  vid_menudrawfn == NULL)`" steps over it. Enter on "Customize controls" opens the keys menu
  (`gfx/menu/title6.lmp`), Quake's over Hexen II's `bindnames`, 14 shown at once (`KEYS_SIZE`) from
  y 80; on "Go to console" opens the console; on "Reset to defaults" runs "`exec default.cfg`". The
  music type steps through `bgmtype` and `bgm_extmusic`, shown "ALL CODECS" (`midi`, `bgm_extmusic`
  1), "MIDI ONLY" (`midi`, 0), "CD" and "None", `bgm_extmusic` read as `bgm_extmusic.integer`.
  `bgm_extmusic` is "`{"bgm_extmusic", "1", CVAR_ARCHIVE}`". At 0, three rules apply:
  - A song named without an extension plays only as MIDI ("`if (! MIDITYPE(handler->type) &&
    (no_extmusic || !bgm_extmusic.value)) goto _next;`"), which this host plays (H2-18.16).
  - A name with an extension plays as named.
  - A CD track that fails to play is not looked for as a file:

  "`if (no_extmusic || !bgm_extmusic.value) return;`". `menu_keys` opens the keys menu from the
  console.
- **H2-27.9** The help menu shows `gfx/menu/help01.lmp` to `help05.lmp`
  (`NUM_HELP_PAGES`), each over the whole screen; up and right go to the next page, down and
  left to the one before, round, and Escape returns to the main menu.
- **H2-27.10** The quit screen scrolls the credits (`M_Quit_Draw`): "`LinePos +=
  host_frametime*1.75;`", once a host frame (H2-27.2), in a text box 38 by 23, 16 lines (`QUIT_SIZE`) from y 52, a line
  starting with a space white and the rest in the menu's colour. Past the end the scroll
  starts again, and from its third time shows the second credits, for the mission pack with
  "`CDAudio_Play (12, false);`", the track played once; past line 55 of the second credits it
  plays `rj/steve.wav` once. `y` and `Y` quit; Escape, `n` and `N` return to the menu it was
  opened from, or the game. The four lines above the credits are the host's own: "Hexen II"
  and "by Raven Software" in the menu's colour, then the host's name and version and
  "preview host" in white, each centred, where uHexen2 names its own version and port.
- **H2-27.11** **Withdrawn** (L-189): it opened Hexen II at its menu with no level when no map
  was given, headless too, where no class can be picked and the game never starts. Replaced by
  H2-27.15.
- **H2-27.12** The menus are drawn from the screen's top: `M_DrawTransPic`, `M_DrawPic` and
  `M_DrawTransPicCropped` place a picture at "`x + ((vid.width - 320)>>1), y`", centring the
  320 columns across and leaving `y` as it is, and `M_DrawCharacter` and `M_DrawBigString`
  the same; the software and GL builds share `menu.c`. Quake's menus under QuakeSpasm's look
  are centred down the screen as well (REND-13.10); Hexen II's are not, under either look.
- **H2-27.13** `Draw_FadeScreen`, behind a menu not drawn over the console, is the GL build's. It
  draws gold over the whole screen, "`glColor4f_fp (248.0/255.0, 220.0/255.0, 120.0/255.0, 0.1);`".
  It then draws 40 specks of the same gold at "`0.018`". Each takes four `rand ()` draws in order:
  "`bx = (rand() % vid.width) - 20; by = (rand() % vid.height) - 20; ex = bx + (rand() % 40) + 20;
  ey = by + (rand() % 40) + 20;`". Each corner is then held to the screen ("`if (bx < 0) bx = 0;`"
  and so on). The specks are drawn anew each frame the menu is.

  The software build instead blends each pixel through `gfx/tinttab2.lmp` (`mainTransTable`) by a
  row picked for each pixel. It fills 2048 rows with "`temp[x] = (164 + rand() % 6) * 256;`". It
  then starts each line at "`pos = &temp[rand() % 256];`" and steps one entry a pixel, "`*pbuf =
  mainTransTable[(*pos)+(*pbuf)]; pos++;`". So a frame draws 2048 and then one a line.

  The host draws the GL build's, Hexen II's look (Justin, 2026-12-11: uHexen2's GL build is the
  reference players expect). Source: `engine/h2shared/gl_draw.c` and `engine/h2shared/draw.c`
  (`Draw_FadeScreen`).
- **H2-27.15** `disconnect` is `CL_Disconnect`: it stops the sounds, the music and the CD
  ("`S_StopAllSounds (true); BGM_Stop(); CDAudio_Stop();`"), stops a playing demo, or else a
  recording, and shuts the level down, the host running on with no level. With no level the
  console is down over the whole screen (`con_forcedup = !cl.worldmodel || cls.signon !=
  SIGNONS;`), the console's commands still run (PHYS-13.14), the menus open over it, and
  `save` prints "Not playing a local game.\n" (PHYS-13.15). Hexen II's `load`, as `map`,
  takes the keys from the console and the menu: "`Key_SetDest (key_game); // remove console
  or menu`" (`Host_Loadgame_f`). A level that fails to spawn leaves the host the
  same way (H2-26.8). Hexen II started with no map opens here, at the menu `hexen.rc` opens
  (H2-26.1), with demo1's files read for the view behind it and no level spawned; Quake and
  QuakeWorld start `start`. Reading demo1 is the host's own: uHexen2 starts with no level at
  all, its `hexen.rc` leaving "`//startdemos demo1 demo2 demo3`" commented out, so its menu
  opens over the console alone. A host with no window (`--headless`) has no menu to pick a class
  from, so with no map it starts demo1 as a new game, as the menu's "`map demo1`" does, the
  player of the class `_cl_playerclass` holds (H2-13.6). Play, starting Hexen II with no map in a
  window, says the host is at its menu with no level. Replaces H2-27.11.

## H2-28 uHexen2's look

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`, the GL build:
`engine/h2shared/gl_draw.c` (`Draw_Init`, `Draw_TextureMode_f`, `Draw_Anisotropy_f`,
`Draw_ConsoleBackground`, `Draw_ConsolePic`, `Draw_Crosshair`), `engine/h2shared/gl_vidsdl.c`
(`VID_ConWidth`, `VID_Init`, `VID_SetGamma`), `engine/h2shared/gl_screen.c`
(`AdaptFovx`, `SCR_TileClear`, `SCR_SetUpToDrawConsole`), `engine/h2shared/gl_model.c`
(`Mod_LoadLighting`, `Mod_LoadAliasModel`, `Mod_LoadTextures`), `engine/h2shared/gl_warp.c`
(`R_InitSky`), `engine/h2shared/gl_rlight.c` (`R_LightPointColor`,
`RecursiveLightPointColor`), `engine/hexen2/gl_rsurf.c` (`R_BuildLightMap`),
`engine/hexen2/gl_rmain.c` (`R_DrawAliasModel`, `R_DrawViewModel`, `R_SetupGL`),
`engine/hexen2/view.c` and `engine/hexen2/host.c` (`Host_FilterTime`, `_Host_Frame`).

Hexen II is drawn as uHexen2's GL build draws it with the settings it ships (Justin,
2026-12-11: uHexen2's GL build is the reference players expect); its software build is the
view-diff's oracle only (VIEWDIFF-7).

- **H2-28.1** The host draws in a third look, uHexen2's (`Look::Hexen2`, `--look uhexen2`),
  which is Hexen II's when no `--look` is given; Quake and QuakeWorld keep QuakeSpasm's
  (REND-13.1). Where uHexen2 has nothing to say, a case only Quake's data reaches, the look
  does as GLQuake's, the code its GL build comes from: a Quake menu's black fade is GLQuake's
  0.8.
- **H2-28.2** Textures and lightmaps. `gl_texturemode` starts at "`int gl_filter_idx = 4; /*
  Bilinear */`", `GL_LINEAR_MIPMAP_NEAREST`; `Draw_TextureMode_f` takes a name equal to one of the
  six, renames one equal in another case ("`Cvar_SetQuick (var, gl_texmodes[i].name);`") and refuses
  the rest with "`bad filter name`", writing the mode in use back. `gl_texture_anisotropy` "1" is
  read as QuakeSpasm's is (REND-13.17): "`if (var->value < 1) Cvar_SetQuick (var, "1");`", above the
  most the most. A brush texture is loaded "`TEX_MIPMAP`", with no replacement image and no fence;
  an alias skin "`tex_mode = TEX_DEFAULT | TEX_MIPMAP;`", mipmapped; the sky's two layers by
  `R_InitSky`, GLQuake's cut, "`TEX_LINEAR`"; the characters "`TEX_ALPHA|TEX_NEAREST`". No texel
  glows. The lightmap is `gl_lightmapfmt` "`GL_RGBA`" (`gl_lightmap_format = GL_RGBA`), each
  channel's sum "`q >>= 7;`" and "`if (q > 255) q = 255;`", never doubled. With `gl_coloredlight`
  "0", `Mod_LoadLighting` reads no `.lit` and copies each sample to the three channels.
  `R_BuildLightMap` then greys the texel, "`t = (int) ((float)q * 0.33f + (float)s * 0.33f +
  (float)r * 0.33f);`". So 100 is 99, and 255, a map with no light data's included, is 252.
- **H2-28.3** Colour. `gamma` "1" (`view.c`: "`cvar_t v_gamma = {"gamma", "1", CVAR_ARCHIVE};`")
  corrects the whole frame through the display's gamma, `VID_SetGamma`'s
  "`SDL_SetGamma(value,value,value);`" with "`(1.0 / v_gamma.value)`". So the palette is used as it
  is, and the frame is raised to `gamma` as QuakeSpasm's is (REND-13.14). `R_PolyBlend` draws the
  screen blend as it is, "`glColor4fv_fp (v_blend);`". There is no `contrast`.
- **H2-28.4** The 2D layer. `VID_ConWidth` makes it `vid_config_consize` "640" wide, held to the
  window's width ("`else if (w > modelist[modenum].width) w = modelist[modenum].width;`"), and "`h =
  w * modelist[modenum].height / modelist[modenum].width;`" high. When that height is under 200
  ("`if (h < 200 /* MIN_HEIGHT */`") it is the window's own size. "`vid.width = vid.conwidth = w;`",
  so everything 2D is on that one layer, as on GLQuake's (REND-13.7): the status bar, the menus from
  its top (H2-27.12), the console as wide as it, the centre print and the pause picture. `R_SetupGL`
  places the view as GLQuake's does, "`// fudge around because of frac screen scale`";
  `SCR_TileClear` writes the right and top rectangles as GLQuake's, "`vid.width - r_refdef.vrect.x +
  r_refdef.vrect.width`" and "`r_refdef.vrect.x + r_refdef.vrect.width`" wide (H2-23.9);
  `Draw_Crosshair` draws at "`scr_vrect.x + scr_vrect.width/2 + cl_crossx.value`" on the layer.
  There is no `lcd_x`. The console holds "`#define CON_TEXTSIZE 16384`" characters and slides at
  `scr_conspeed` a second, as id's (CON-3).
- **H2-28.5** The console's background, `Draw_ConsoleBackground`: "`alpha = (lines > y) ?
  1.0f : 1.1f * lines / y;`" with "`y = (vid.height * 3) >> 2;`", held to 1 as a colour is,
  and drawn by `Draw_ConsolePic` from the layer's top to `lines`, its texture from "`ofs =
  (gl_constretch.integer) ? 0.0f : (vid.conheight - lines) / (float) vid.conheight;`" to 1
  with `gl_constretch` "0": the picture's foot at the console's. `Draw_ConsoleVersionInfo`
  then writes the engine's name and version on it in the font's second half, "`*ptr |
  0x100`", from "`int x = vid.conwidth - (strlen(ver) * 8 + 11);`" and "`int y = lines -
  14;`"; the host writes its own, `QuakeC Studio` and its version.
- **H2-28.6** Alias models' light, the RGBA build's. `R_LightPointColor` is 255 in each channel with
  no light data. Otherwise it is the light of the first lit world face below the point within 2048
  units ("`end[2] = p[2] - 2048;`"). The texel is found as "`ds = (int) ((float) DotProduct(mid,
  surf->texinfo->vecs[0]) + surf->texinfo->vecs[0][3]);`" and read between its four nearest samples,
  as QuakeSpasm's is (REND-13.20). Each style's sum is an `int` the float product is added to. A
  face with no samples ends the search with no light ("`if (surf->samples) { ... } return true;`").
  A model's light is found at "`adjust_origin[2] += (e->model->mins[2] + e->model->maxs[2]) / 2;`",
  its bounds its vertices' widened by 10 ("`mod->mins[2] = aliasmins[2] - 10;`", "`mod->maxs[2] =
  aliasmaxs[2] + 10;`", from "`32768`" and "`-32768`"); the view model's at its origin, each channel
  raised to 24 ("`if (lightcolor[0] < 24) lightcolor[0] = 24;`"). Each dynamic light with a radius
  adds "`lightcolor[0] += (cl_dlights[lnum].color[0] * add);`" for "`add = cl_dlights[lnum].radius -
  VectorLengthFast(dist);`" above 0, the distance from the entity's origin and `VectorLengthFast`
  "`Q_sqrt(DotProduct((a),(a)))`"; nothing caps the colour, "`VectorScale(lightcolor, 1.0f / 200.0f,
  lightcolor);`", and each vertex is "`l = shadedots[verts->lightnormalindex]; glColor4f_fp (l *
  lightcolor[0], ...)`", the colour shade not applied and nothing doubled. A light given rather than
  found is H2-22.1's in the same form.
- **H2-28.7** The host's clock, `Host_FilterTime`: no frame comes sooner than "`1.0/72.0`"; a frame
  is `host_framerate` when that is above 0, else at least "`0.001`", and held to 0.05 only "`if
  (host_frametime > 0.05 && !sys_adaptive.integer)`", `sys_adaptive` being "1". Then `_Host_Frame`
  runs the server in slices, each "`if (host_frametime > 0.05) host_frametime = 0.05;`". A frame
  over "`1.0`" runs one. After each slice, "`total_host_frametime -= 0.05;`". When what is left is
  above 0 and under 0.05 it goes back to the next frame ("`save_host_frametime -=
  total_host_frametime; oldrealtime -= total_host_frametime;`"). Otherwise the slices go on while it
  is above 0. There is no `host_maxfps` nor `host_timescale`.
- **H2-28.8** The view's width: `AdaptFovx` with "`{"fov_adapt", "1", CVAR_ARCHIVE}; //
  "Hor+" scaling`", QuakeSpasm's (REND-13.6).

## H2-29 Several players

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`:
`engine/hexen2/cl_main.c` (`CL_SignonReply`), `engine/hexen2/host_cmd.c` (`Host_Class_f`,
`Host_Spawn_f`), `engine/h2shared/pr_cmds.c` (`PF_setclass`), and the game code's
`gamecode/hc/h2/client.hc` (`PutClientInServer`).

The inventory of Hexen II's server and client path beyond one player (L-126), against Quake's
(NET-7, BOT-1). What is not listed here runs as Quake's. The server keeps each client's slot
(`Lifecycle::Hexen2`). Each local client joins through its loopback (NET-7.3) and reads only what
its slot was sent. The frame, the moves and the messages are per slot as in Quake.

- **H2-29.1** A client tells the server its class as it signs on: `CL_SignonReply` sends
  "`name \"%s\"\n`", then "`playerclass %i\n`" of `cl_playerclass.integer`, then
  "`color %i %i\n`" (H2-13.6), so `Host_Class_f`, run for that client, sets
  "`host_client->playerclass = newClass;`" before `Host_Spawn_f` copies it to the edict,
  "`ent->v.playerclass = host_client->playerclass;`", ahead of `ClientConnect` and
  `PutClientInServer`. The first local client's class is `_cl_playerclass`; each other local
  client sends a class of its own the same way (H2-29.2), and so does a bot (BOT-10.1).
  A class a client sent stays its slot's on the next level, since `Host_Class_f` keeps the
  class a client already has ("`if (sv.loadgame || host_client->playerclass)`").
- **H2-29.2** The preview host's local clients after the first, and its bots (BOT-10.1), each send a
  class. The first player is in slot 0. The client in slot `n` takes the class `n` places after the
  first player's `_cl_playerclass`, in the order Paladin, Crusader, Necromancer, Assassin, then
  Paladin again. So no two players share a class until there are five. A first class that is none of
  the four, the Demoness's or 0, counts as the Paladin; the Demoness is never given, since
  `Host_Class_f` takes her only with the mission pack's progs ("`progs.dat in use doesn't support
  that class.`").
- **H2-29.3** A client whose class is 0 is given one by the game code: `PutClientInServer`'s "`if
  (self.playerclass == CLASS_NONE)`" calls `setclass` with "`rint(random(1,4))`" on a registered
  game. Besides setting the edict's field (H2-4.16), `PF_setclass` sends the client `svc_stufftext`
  and "`playerclass %i\n`" of the class, by `Host_ClientCommands` ("`MSG_WriteByte
  (&host_client->message, svc_stufftext);`"). It also sets "`client->playerclass = newclass;`". So
  the server's slot holds the class the game chose and tells it to every client that joins after
  (`Host_Spawn_f`'s `svc_updateclass`). An edict that is not a client's is treated as H2-4.16 says.
  With `randomclass` in deathmatch, "`if(deathmatch&&randomclass)`" clears the class each time the
  client is put in the server, so a class sent at signon gives way to a random one there as for any
  client.
- **H2-29.4** Hexen II's `Host_Spawn_f` clears the client's message before the entrance script: "`//
  send all current names, colors, and frag counts`" then "`SZ_Clear (&host_client->message);`" come
  ahead of "`// run the entrance script`". Quake's clears it after `PutClientInServer` (NET-2.4). So
  what `ClientConnect` and `PutClientInServer` write to the client is sent ahead of the spawn
  message, for a loaded game or a restored player as for a new one. `setclass`'s "`playerclass
  %i\n`" (H2-29.3) and `sprint` are among it.

## H2-30 Levels made for Hexen II

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`: the game code's
`gamecode/hc/h2/` (`spider.hc`, `imp.hc`, `archer.hc`, `skullwiz.hc`, `mummy.hc`,
`scorpion.hc`, `medusa.hc`, `mezzoman.hc`, `items.hc`, `wp_art.hc`, `artifact.hc`).

What the map editor reads of a Hexen II game, and what `map.generate` (L-48) places in a level
made for it (L-198). The level's rooms, paths and locks are made as Quake's are; only the
classes it is filled with, and where the editor finds the game's textures, are Hexen II's.

- **H2-30.1** The map editor reads a Hexen II game's levels, for the textures they hold, as the
  host loads them: on Hexen II's search path (H2-8), `data1` and its paks, and in Hexen II's
  BSP format (H2-10.1). Quake's search path has no `data1`, and a Hexen II level read as
  Quake's has 80-byte models where 64 are looked for, so neither finds a texture.
- **H2-30.2** Its monsters are three for each third of a level, in the order of the health
  their spawn functions give: `monster_spider_yellow_small`, "`30 // SPIDER_YELLOW_SMALL`" of
  `SpiderHealth`; `monster_imp_fire`, "`init_imp(0);`" and so
  "`self.health = 75+self.skin*25;`", 75; `monster_archer`, "`self.health = 80;`"; then
  `monster_imp_ice`, "`init_imp(1);`", 100; `monster_skull_wizard`, "`self.health = 150;`";
  `monster_mummy`, "`self.health = 200;`"; then `monster_scorpion_black`, 200 (`ScorpionInit`,
  "`self.health = 200;`" for any scorpion not `SCORPION_YELLOW`); `monster_medusa`,
  "`self.health = 250;`"; and `monster_werepanther`, "`self.health=400;`" for
  "`if(self.classname=="monster_werepanther")`".
- **H2-30.3** Its weapons are `wp_weapon2` and `wp_weapon3` (`wp_art.hc`), each class's second
  and third; the fourth is two pieces, `wp_weapon4_head` and `wp_weapon4_staff`, and is not
  placed. Its supplies are `item_health`, `item_mana_green`, `item_mana_blue`,
  `item_mana_both` and `item_armor_amulet`, each a box about its origin,
  "`(-8 -8 -45) (8 8 20)`" in its `QUAKED` line (`items.hc`), set down as a point
  ("`self.hull=HULL_POINT;`").
- **H2-30.4** A secret room's reward is `art_tomeofpower`, "`/*QUAKED art_tomeofpower (.0 .0 .5)
  (-8 -8 -44) (8 8 20) FLOATING`" (`artifact.hc`), about its origin. Hexen II's
  `item_megahealth`, Quake's reward, has no model: its `setmodel` is commented out,
  "`//rj	setmodel(self, "maps/b_bh100.bsp");`".
- **H2-30.5** A level made for Hexen II has no door locked by a key: `gamecode/hc/h2` defines no
  `item_key1` or `item_key2`, its doors being locked by puzzle pieces. Its locks are the
  others, a button and an arena (`func_button`, `trigger_counter`), whose classes it defines
  as Quake's code does, with `func_door`, `func_plat`, `func_door_secret`, `trigger_secret`,
  `trigger_teleport`, `info_teleport_destination` and `light_torch_small_walltorch`.
- **H2-30.6** A project whose classes cannot be read, as the command line's, is filled with the
  classes of the game it plays: Hexen II's (H2-30.2 to H2-30.5) for Hexen II, Quake's for the
  rest.
- **H2-30.7** Hexen II's waters are the textures whose names start with `*rtex078` and `*lowlight`,
  the two liquids its engine draws translucent (H2-22.14). They are to a level what Quake's `*water`
  textures are: a pit may hold one, and a lake holds one.
- **H2-30.8** A generated level's music is a `MIDI` key (H2-13.4), one of the three songs that every
  edition has: `casa1`, `casa2` and `egyp3`, which `world.hc` lists as `demo1`'s, `demo2`'s and
  `ravdm1`'s.
- **H2-30.9** A Hexen II player climbs out of a liquid over an edge at most 22 units above its
  surface, where Quake's climbs over 28 (PHYS-9.5). `CheckWaterJump` (`client.hc`) needs both of
  these ahead of the player:
  - Something solid at "`self.origin + self.proj_ofs - '0 0 8'`". The player's `proj_ofs` is
    `'0 0 44'`, so this is 36 above its feet.
  - Open space at "`self.origin_z + self.proj_ofs_z + 6`", which is 50 above its feet.

  A generated level's pits and lakes keep their liquid 16 under the edge, for both games.

## H2-31 Compiling maps for Hexen II

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`: the map tools'
`utils/qbsp/brush.c` (`hull_size_h2`, `hull_size_mp`, `Brush_LoadEntity`) and
`utils/common/bspfile.c` (`SwapBSPFile`); `ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266`:
`common/bspfile.cc` (`gamedef_h2_t::get_hull_sizes`, `bspver_h2`, `bspver_h2bsp2`).

How `qs-map-bsp`, `qs-map-vis` and `qs-map-light` make a map for Hexen II (L-198), and how the
workbench chooses them. A Hexen II map is a Quake map with Hexen II's models (H2-10.1) and its
own clipping hulls; the version number does not say which, so each tool is told the game.

- **H2-31.1** A map compiled for Hexen II, in either dialect, has Hexen II's models: 80 bytes,
  eight head nodes, as uHexen2's tools write them
  (`for (j = 0 ; j < MAX_MAP_HULLS ; j++) d->headnode[j] = LittleLong (d->headnode[j]);`) and
  as ericw-tools' do in BSP29 and BSP2 alike (`{"models", sizeof(dmodelh2_t)}` in `bspver_h2`
  and `bspver_h2bsp2`). Hull 0 and hulls 1 to 5 have head nodes; hulls 6 and 7 are 0. A map
  compiled for Quake keeps Quake's 64-byte models with four.
- **H2-31.2** Hulls 1 to 5 are grown from each brush by the tools' default table, uHexen2's
  `hull_size_mp` ("`// mission pack sizes for #5 and #6`"), which ericw-tools' `gamedef_h2_t`
  repeats: hull 1 "`{ -16, -16, -32 }, { 16, 16, 24 }`", hull 2
  "`{ -24, -24, -20 }, { 24, 24, 20 }`", hull 3 "`{ -16, -16, -16 }, { 16, 16, 12 }`", hull 4
  "`{ -8, -8, -8 }, { 8, 8, 8 }`" and hull 5 "`{ -28, -28, -40 }, { 28, 28, 40 }`". Each is the
  creature's box of H2-10.3 turned about, so a face moves out by the table's `maxs`. uHexen2's
  `-oldhullsize` chooses `hull_size_h2` instead (`if (oldhullsize) hull_size = hull_size_h2;`,
  "`// original H2 sizes for #5 and #6`": hull 4 "`{ -40, -40, -42 }, { 40, 40, 42 }`", hull 5
  "`{ -48, -48, -50 }, { 48, 48, 50 }`"), which `Compiler::with_hexen2_hulls` chooses in either
  dialect; ericw-tools has no such option and keeps the original hull 4 only as a comment
  ("`// {{-40, -40, -42}, {40, 40, 42}} = original game`"). The engine's hull 5, `//golem`, is
  (-48, -48, -50) to (48, 48, 50) (H2-10.3), larger than the default table's: a level compiled
  with the default, by either tool or by this one, clips the golem by the smaller box.
- **H2-31.3** Vis and light read a map compiled for Hexen II as Hexen II's and write it back
  as Hexen II's, with its visibility and its lightmaps. Told it is Quake's, they refuse it, the
  model lump's size being no multiple of Quake's models (H2-10.1).
- **H2-31.4** The workbench compiles, vises and lights a map, and reads an opened BSP, as the
  played game's (PRJ-3.13): `map.compile`, Play from here, the full build, the map profile's
  steps, `map.generate`'s count of the faces in view, the spawn `map.logic_issues` reads, and what `map.open`,
  `map.playability`, the budget, the release checklist and the editor's views read of a BSP.
- **H2-31.5** The workbench spawns a map of a project that plays Hexen II with the program read as
  Hexen II's, its header CRC Hexen II's (H2-1.1). This covers `map.logic_issues`, `map.filter`,
  `map.balance` and the others that spawn the open map (DIFF-3.5). A program with Quake's CRC is
  refused as the engine refuses it. With no install read, the map spawns as the full game,
  `registered` 1 (H2-8.7). The demo's `registered` 0 skips `precache_model2` (H2-4.8), and the spawn
  functions of the registered game's monsters (`monster_werejaguar`'s "`precache_model2
  ("models/mezzoman.mdl");`", `monster_mummy`'s, `monster_scorpion_black`'s) then stop at
  `setmodel`'s "`no precache`" (H2-4.9); the classes a level made for Hexen II holds (H2-30.2) are
  those monsters. A Quake project spawns as before, with the engine's default edition.
